//! `bridge`: create the Rattle crate for one unit, with its harness, specs, proofs and TASK.md.

use crate::check::Report;
use crate::harness;
use crate::project::{Level, MANIFEST, Manifest, Original, Project, relative_to};
use crate::sig::{self, Signature, Ty};
use crate::source;
use anyhow::{Context, Result, bail};
use serde_json::json;
use std::fmt::Write;
use std::path::{Path, PathBuf};

pub struct BridgeArgs {
    pub original: Option<PathBuf>,
    pub function: String,
    pub lang: Option<String>,
    pub sig: Option<String>,
    pub level: Level,
    pub out: Option<PathBuf>,
    pub rattle_home: Option<PathBuf>,
    pub original_cmd: Option<Vec<String>>,
    /// Struct declarations, `struct Point { x: i32, y: i32 }`, for types the source doesn't
    /// declare in a way that can be read.
    pub types: Vec<String>,
    pub cases: usize,
    pub seed: u64,
    pub force: bool,
}

pub fn detect_lang(path: &Path) -> Option<&'static str> {
    Some(match path.extension()?.to_str()? {
        "py" => "python",
        "ts" | "mts" | "cts" | "tsx" => "typescript",
        "js" | "mjs" | "cjs" => "javascript",
        "rs" => "rust",
        "go" => "go",
        "c" | "h" => "c",
        _ => return None,
    })
}

pub fn bridge(a: BridgeArgs) -> Result<Report> {
    let lang = match (&a.lang, &a.original, &a.original_cmd) {
        (Some(l), _, _) => l.clone(),
        (None, _, Some(_)) => "cmd".to_string(),
        (None, Some(p), None) => detect_lang(p)
            .with_context(|| format!("can't tell the language of {}: pass --lang", p.display()))?
            .to_string(),
        (None, None, None) => bail!("give the original file, or --original-cmd"),
    };
    let source_text = match &a.original {
        Some(p) => {
            Some(std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?)
        }
        None => None,
    };
    let given = sig::parse_decls(&a.types)?;
    let (sig, types) = match (&a.sig, &source_text) {
        (Some(s), src) => {
            let mut env = given.clone();
            if let Some(src) = src {
                for d in sig::source_structs(&lang, src) {
                    if !env.iter().any(|e| e.name == d.name) {
                        env.push(d);
                    }
                }
            }
            let sig = Signature::parse_with(s, &env)?;
            let types = sig.struct_decls();
            (sig, types)
        }
        (None, Some(src)) => {
            let i = sig::infer(&lang, src, &a.function, &given)?;
            (i.sig, i.types)
        }
        (None, None) => bail!("with --original-cmd, give the signature with --sig"),
    };
    if matches!(lang.as_str(), "python" | "typescript" | "javascript")
        && sig.params.iter().any(|p| p.ty.contains_result())
    {
        bail!(
            "{lang} has no Result to pass in: a Result parameter can only be recorded from a Rust original or --original-cmd"
        );
    }
    if sig.name != a.function {
        bail!(
            "the signature names `{}`, but the function is `{}`",
            sig.name,
            a.function
        );
    }
    if a.original_cmd.is_none() && matches!(lang.as_str(), "go" | "c") {
        bail!(
            "{lang} has no built-in harness yet: build a small program that speaks the wire format (`rattle-anything explain wire`) and pass it as --original-cmd"
        );
    }
    let dir = a
        .out
        .clone()
        .unwrap_or_else(|| PathBuf::from("rattle").join(format!("{}-rt", sig.name)));
    if dir.join(MANIFEST).exists() && !a.force {
        bail!(
            "{} already holds a bridged unit. Use `bridge --refresh {}` to rewrite its harness, or --force to start over",
            dir.display(),
            dir.display()
        );
    }
    std::fs::create_dir_all(dir.join("src"))?;
    std::fs::create_dir_all(dir.join("harness/src"))?;
    let rattle_home = a
        .rattle_home
        .clone()
        .or_else(|| std::env::var_os("RATTLE_HOME").map(PathBuf::from))
        .map(|p| std::fs::canonicalize(&p).unwrap_or(p));

    let manifest = Manifest {
        version: 1,
        unit: sig.name.clone(),
        signature: sig.to_string(),
        types,
        level: a.level,
        original: Original {
            lang: lang.clone(),
            path: a.original.as_ref().map(|p| relative_to(p, &dir)),
            function: a.function.clone(),
            cmd: a.original_cmd.clone(),
        },
        rattle_home: rattle_home.as_ref().map(|p| p.display().to_string()),
        seed: a.seed,
        cases: a.cases,
        lock: None,
    };
    let project = Project {
        dir: dir.clone(),
        manifest,
    };
    project.save()?;

    let rust_original = (lang == "rust").then(|| source_text.clone()).flatten();
    write_crate(&project, &sig, rust_original.as_deref())?;

    let mut text = String::new();
    let _ = writeln!(
        text,
        "Bridged `{}` into {} at {}.",
        sig.name,
        dir.display(),
        a.level
    );
    let _ = writeln!(text, "  signature  {sig}");
    let _ = writeln!(text, "  claim      {}", a.level.claim());
    let _ = writeln!(text, "  port       {}", dir.join(a.level.file()).display());
    let _ = writeln!(text, "  task       {}", dir.join("TASK.md").display());
    if rattle_home.is_none() {
        let _ = writeln!(
            text,
            "\nRATTLE_HOME isn't set, so MODULE.bazel has a placeholder path. Set it to the folder of Rattle's repository (with rattle/ and antt/) before a Rattle build."
        );
    }
    let _ = writeln!(text, "\nNext: rattle-anything record {}", dir.display());
    Ok(Report {
        text,
        ok: true,
        json: json!({"dir": dir, "signature": sig.to_string(), "level": a.level.name()}),
    })
}

/// Rewrites the generated files (harness, BUILD files, TASK.md), keeping the port, specs and proofs.
pub fn refresh(project: &Project) -> Result<Report> {
    let sig = project.sig()?;
    write_generated(project, &sig)?;
    Ok(Report {
        text: format!(
            "Refreshed the harness and BUILD files of {}.\n",
            project.dir.display()
        ),
        ok: true,
        json: json!({"dir": project.dir}),
    })
}

fn write_crate(project: &Project, sig: &Signature, rust_original: Option<&str>) -> Result<()> {
    let dir = &project.dir;
    let level = project.manifest.level;
    write_generated(project, sig)?;
    write_new(
        &dir.join(".gitignore"),
        "bazel-*\n.rattle-anything/*\n!.rattle-anything/cases.jsonl\n",
    )?;
    write_new(
        &dir.join(level.file()),
        &port_source(project, sig, rust_original),
    )?;
    if level >= Level::PanicFree {
        write_proof_files(project, sig)?;
    }
    Ok(())
}

/// `specs/` and `proofs/`, for a unit at L1 or above. Files that exist are kept.
pub fn write_proof_files(project: &Project, sig: &Signature) -> Result<()> {
    let dir = &project.dir;
    let level = project.manifest.level;
    std::fs::create_dir_all(dir.join("specs"))?;
    std::fs::create_dir_all(dir.join("proofs"))?;
    write_new(&dir.join("specs/Lib.antt"), &specs_lib(sig, level))?;
    write_new(&dir.join("proofs/Lib.antt"), &proofs_lib(project))?;
    write_new(&dir.join("proofs/Invariants.antt"), &invariants(project))?;
    write_generated(project, sig)
}

fn write_new(path: &Path, text: &str) -> Result<()> {
    if !path.exists() {
        std::fs::write(path, text)?;
    }
    Ok(())
}

fn write_generated(project: &Project, sig: &Signature) -> Result<()> {
    let dir = &project.dir;
    let home = project
        .rattle_home()
        .map(|h| h.join("rattle").display().to_string());
    let module = format!(
        "# Generated by rattle-anything. A Bazel module for one port, outside Rattle's repository.\n\
         module(name = \"rattle_port_{name}\")\n\n\
         bazel_dep(name = \"rattle\")\n\
         local_path_override(\n    module_name = \"rattle\",\n    path = \"{path}\",{note}\n)\n",
        name = sig.name.to_lowercase(),
        path = home
            .clone()
            .unwrap_or_else(|| "/path/to/rattle/rattle".into()),
        note = if home.is_none() {
            "  # Set RATTLE_HOME and run `rattle-anything bridge --refresh`."
        } else {
            ""
        }
    );
    std::fs::write(dir.join("MODULE.bazel"), module)?;
    if let Some(h) = project.rattle_home() {
        std::fs::write(
            dir.join(".bazelrc"),
            format!(
                "# Rattle's options for builds outside its repository, such as its toolchain path.\ntry-import {}/rattle/user.bazelrc\n",
                h.display()
            ),
        )?;
        if let Ok(v) = std::fs::read_to_string(h.join("rattle/.bazelversion")) {
            std::fs::write(dir.join(".bazelversion"), v)?;
        }
    }
    std::fs::write(
        dir.join("BUILD.bazel"),
        "# Generated by rattle-anything.\nload(\"@rattle//bazel:rules.bzl\", \"rattle_library\")\n\n\
         # The port. Building it checks every proof. `rattle-anything gate` refuses this rule if it\n\
         # gains `proved = False`, `unproved`, `axioms` or `proves_on_build = False`, unless the\n\
         # user allowed them in the contract lock.\n\
         rattle_library(\n    name = \"port\",\n    deps = [\"@rattle//library/std\"],\n)\n",
    )?;
    std::fs::write(
        dir.join("harness/BUILD.bazel"),
        "# Generated by rattle-anything.\nload(\"@rattle//bazel:rules.bzl\", \"rattle_binary\")\n\n\
         # Replays recorded cases against //:port. It only feeds inputs and prints results, so it\n\
         # skips proofs to build fast; //:port is proved on its own by `bazel build //:port`.\n\
         rattle_binary(\n    name = \"harness\",\n    deps = [\"//:port\", \"@rattle//library/std\"],\n    proved = False,\n    o3 = True,\n)\n",
    )?;
    std::fs::write(
        dir.join("harness/src/main.rs"),
        harness::rust(sig, "port", ""),
    )?;
    std::fs::write(dir.join("TASK.md"), task(project, sig))?;
    Ok(())
}

fn port_source(project: &Project, sig: &Signature, rust_original: Option<&str>) -> String {
    let level = project.manifest.level;
    let original_item = rust_original.and_then(|src| {
        let f = source::find_fn(src, &sig.name)?;
        Some((
            src[f.body_open..=f.body_close].to_string(),
            src[f.item_start..=f.body_close].to_string(),
        ))
    });
    let from = project
        .manifest
        .original
        .path
        .clone()
        .unwrap_or_else(|| "the original command".into());
    let structs = struct_items(sig, level);
    if level == Level::Safe {
        let mut s = format!(
            "//! Port of `{}` from {from}, in Rattle's Rust dialect. Rattle proves it memory safe\n\
             //! with no contracts; it may still panic. Climb the ladder by renaming this file to\n\
             //! lib.rt (`rattle-anything explain ladder`).\n\n",
            sig.name
        );
        s.push_str(&structs);
        match original_item {
            Some((_, item)) => {
                let item = if item.contains(&format!("pub fn {}", sig.name)) {
                    item
                } else {
                    item.replacen(
                        &format!("fn {}", sig.name),
                        &format!("pub fn {}", sig.name),
                        1,
                    )
                };
                s.push_str(&item);
                s.push('\n');
            }
            None => {
                let _ = writeln!(
                    s,
                    "pub {sig} {{\n    todo!(\"port {} from {from}\")\n}}",
                    sig.name
                );
            }
        }
        return s;
    }
    let mut s = String::new();
    let _ = writeln!(
        s,
        "//! Port of `{}` from {from}, at {level}: {}.\n",
        sig.name,
        level.claim()
    );
    let _ = writeln!(s, "#![targets(\"x86_64-linux\")]\n");
    s.push_str(&structs);
    let mark = if level == Level::PanicFree {
        "#[never_panics]"
    } else {
        "#[total]"
    };
    let _ = writeln!(s, "{mark}");
    let _ = writeln!(s, "pub {sig}");
    let outs = outputs(sig);
    if level == Level::Correct && !outs.is_empty() {
        let call = format!("specs.{} {}", sig.name, sig.clause_args().join(" "));
        if outs.len() == 1 {
            let _ = writeln!(s, "    ensures {{ {} ≡ {call} }}", outs[0].0);
        } else {
            let parts: Vec<String> = outs
                .iter()
                .enumerate()
                .map(|(i, (o, _))| format!("({o} ≡ ({call}).{i})"))
                .collect();
            let _ = writeln!(s, "    ensures {{ {} }}", parts.join(" × "));
        }
    }
    match original_item {
        Some((body, _)) => {
            let _ = writeln!(s, "{body}");
        }
        None => {
            let _ = writeln!(s, "{{\n    todo!(\"port {} from {from}\")\n}}", sig.name);
        }
    }
    s
}

/// What a call gives back, as clauses name it: `result` unless the function returns `()`,
/// then `v.new` for each `&mut` parameter.
fn outputs(sig: &Signature) -> Vec<(String, Ty)> {
    let mut outs = Vec::new();
    if sig.ret != Ty::Unit {
        outs.push(("result".to_string(), sig.ret.clone()));
    }
    for p in sig.mutables() {
        outs.push((format!("{}.new", p.name), p.ty.owned()));
    }
    outs
}

/// The structs a signature names, declared with public fields. In plain Rattle a type is
/// linear unless it derives `Drop`; plain data should drop like it does in the original.
fn struct_items(sig: &Signature, level: Level) -> String {
    let mut found = Vec::new();
    for p in &sig.params {
        p.ty.collect_structs(&mut found);
    }
    sig.ret.collect_structs(&mut found);
    let mut s = String::new();
    for (name, fields) in found {
        if level > Level::Safe {
            s.push_str("#[derive(Drop)]\n");
        }
        let _ = writeln!(s, "pub struct {name} {{");
        for (f, t) in fields {
            let _ = writeln!(s, "    pub {f}: {t},");
        }
        s.push_str("}\n\n");
    }
    s
}

/// The import block that the `rattle` skill gives for every AnTT file.
pub const ANTT_IMPORTS: &str = "from Prim.Native.Nat use suc, zero
from RattleGenerated.Prelude use
    Bool, Err, List, None, Ok, Option, Result, Some, [], bit_and, bit_or, bit_xor, cond, drop, eqb, false,
    inl, inr, leb, length, ltb, max, min, not, pos, refl, take, true, ℕ, ℤ, ⊤, ◌%◌, ◌&&◌, ◌*◌, ◌*ℤ◌, ◌++◌,
    ◌+◌, ◌+ℤ◌, ◌-◌, ◌-ℤ◌, ◌/◌, ◌<◌, ◌<ℤ◌, ◌>◌, ◌^◌, ◌||◌, ◌↔◌, ◌∷◌, ◌≡◌, ◌≢◌, ◌≤◌, ◌≤ℤ◌, ◌≥◌, ◌⊎◌
from Rattle.core.specs.Lemmas.Unsafe.Elements use
    at_back, at_bound, at_front, at_set, at_set_other, at_set_same, at_take, drop_next, has_some,
    swap_permutes, take_next
from native.List use
    elements, get_elem?, get_elem?-eq-get_or, get_elem?-eq-none, get_or, lengths, replicate, set
from std.List use Perm, append-nil, append_assoc, map, reverse
use std.List.Perm
from std.Path use ap, subst, sym, ◌∙◌
";

fn specs_lib(sig: &Signature, level: Level) -> String {
    let mut s = String::from(
        "-- The vocabulary of the port's contracts, in AnTT. Contracts name it as `specs.NAME`.\n",
    );
    s.push_str(ANTT_IMPORTS);
    s.push('\n');
    let outs = outputs(sig);
    let mut prelude = Vec::new();
    let mut structs = Vec::new();
    for p in &sig.params {
        p.ty.antt_imports(&mut prelude, &mut structs);
    }
    sig.ret.antt_imports(&mut prelude, &mut structs);
    if !structs.is_empty() {
        let _ = writeln!(s, "from Rattle.port.types use {}\n", structs.join(", "));
    }
    if level == Level::Correct && !outs.is_empty() {
        let mut tys: Vec<String> = sig.params.iter().map(|p| p.ty.antt()).collect();
        let out = outs
            .iter()
            .map(|(_, t)| {
                let a = t.antt();
                if outs.len() > 1 && a.contains(' ') {
                    format!("({a})")
                } else {
                    a
                }
            })
            .collect::<Vec<_>>()
            .join(" × ");
        tys.push(out);
        let args: Vec<String> = sig.params.iter().map(|p| p.name.clone()).collect();
        let _ = writeln!(
            s,
            "-- TODO: say what `{name}` returns, as plainly as the original does it. This is the claim\n\
             -- that the proof checks, so keep it independent of the port's algorithm. Write\n\
             -- `abbrev pub` so that clauses can name it and tactics see inside, also when it recurs.\n\
             -- Uncomment once it has a body:\n\
             --\n\
             -- abbrev pub {name} : {ty}\n\
             -- {name} {args} = ?",
            name = sig.name,
            ty = tys.join(" → "),
            args = args.join(" "),
        );
        if sig.contains_f64() {
            s.push_str("--\n-- Floats: the default tactic doesn't know `Float`. See the Floats section of the rattle\n-- skill's references/lemmas.md, and rattle/tests/programs/quadratic/roots.\n");
        }
    }
    s
}

fn proofs_lib(project: &Project) -> String {
    let _ = project;
    format!(
        "from RattleGenerated.Prelude use ThisTarget\nmod proofs ⦃this_target : ThisTarget⦄ where\n\n\
         {ANTT_IMPORTS}\n\
         -- The tactic that tries every goal you don't answer yourself. When open goals need lemmas,\n\
         -- replace this line with a rule set, as in Rattle's `rattle` skill:\n\
         --   from Rattle.core.specs.Lemmas.Auto use auto\n\
         --   pub ruleset default_tactic = (auto, append-nil, append_assoc, my-lemma)\n\
         pub from Rattle.core.specs.Lemmas.Auto use auto as default_tactic\n\n\
         -- Answer the goals that are left here, one at a time, by the name the build prints:\n\
         -- pub NAME-GOAL {{𝓁}} : NAME-GOAL-goal {{𝓁}}\n\
         -- NAME-GOAL known = grind (..)\n"
    )
}

fn invariants(project: &Project) -> String {
    let unit = &project.manifest.unit;
    format!(
        "from RattleGenerated.Prelude use ThisTarget\nmod invariants ⦃this_target : ThisTarget⦄ where\n\n\
         {ANTT_IMPORTS}\n\
         -- Every loop needs an invariant here, and a `while` or `loop` in total code a measure too.\n\
         -- A loop is named after its `for` variable, or the first variable of its condition. Label\n\
         -- loops ('scan: while) to choose the name. For example:\n\
         --\n\
         -- from Rattle.port.crate.given use {unit}-given\n\
         --\n\
         -- abbrev pub {unit} {{𝓁}} : {unit}-given {{𝓁, _}}\n\
         -- {unit} = record {{\n\
         --   loop-i = λ now. now.i ≤ length now.xs.now;\n\
         --   loop-i-measure = λ now. length now.xs - now.i;\n\
         -- }}\n"
    )
}

fn task(project: &Project, sig: &Signature) -> String {
    let m = &project.manifest;
    let level = m.level;
    let file = level.file();
    let original = m
        .original
        .path
        .clone()
        .or_else(|| m.original.cmd.as_ref().map(|c| c.join(" ")))
        .unwrap_or_default();
    let mut s = String::new();
    let _ = writeln!(s, "# Port `{}` to Rattle at {level}\n", sig.name);
    let _ = writeln!(
        s,
        "- Original: `{original}` ({}), function `{}`",
        m.original.lang, m.original.function
    );
    let _ = writeln!(s, "- Signature: `{sig}`");
    let _ = writeln!(s, "- Claim when done: {}", level.claim());
    let _ = writeln!(
        s,
        "- Write the port in `{file}`. Don't edit `harness/` or the BUILD files.\n"
    );
    s.push_str("## The loop\n\n```sh\n");
    let _ = writeln!(
        s,
        "rattle-anything record .            # once: ground truth from the original"
    );
    let _ = writeln!(
        s,
        "rattle-anything diff . --runner preview   # seconds: behavior only, contracts stripped"
    );
    let _ = writeln!(
        s,
        "rattle-anything lint .              # Rattle traps in the port, specs and BUILD files"
    );
    if level >= Level::PanicFree {
        let _ = writeln!(
            s,
            "bazel run //:port.dev               # open goals, with the facts each one may use"
        );
    }
    let _ = writeln!(
        s,
        "rattle-anything diff .              # through Rattle's own build"
    );
    if level == Level::Correct {
        let _ = writeln!(
            s,
            "rattle-anything contract lock .     # the user reviews the contract, then locks it"
        );
        let _ = writeln!(
            s,
            "rattle-anything mutate .            # planted bugs: each must fail the cases or the proof"
        );
    }
    let _ = writeln!(
        s,
        "rattle-anything gate .              # done only when this passes"
    );
    s.push_str("```\n\n");
    s.push_str("## Rules\n\n");
    s.push_str("- Match the original on every recorded case. Where it fails (an exception, a value outside the type), a port that can't panic leaves the input out with a `requires`, or returns Option/Result. The user accepts how many inputs are left out.\n");
    s.push_str("- Never get a pass by weakening a contract, strengthening a `requires`, or adding `proved = False`, `unproved` or `axioms`. If a goal can't be proved, say which and why.\n");
    s.push_str("- Don't edit the spec or the contract after `contract lock`. The gate compares them with the lock, and only the user relocks.\n");
    s.push_str(
        "- A contract can be too weak and still prove. `mutate` plants bugs; each must fail.\n\n",
    );
    if level >= Level::PanicFree {
        s.push_str("## Rattle habits\n\n");
        s.push_str("- `+`, `-`, `*`, `[i]`, `as` and float operators are proof goals: nothing checks them at run time. Use `wrapping_add` and friends where the original wraps.\n");
        s.push_str("- Prefer `for` loops and indices to iterator chains and closures, which are hard to prove things about.\n");
        s.push_str("- Every loop needs an invariant in `proofs/Invariants.antt`; a `while` in total code also needs a measure.\n");
        s.push_str("- Structs and enums are linear unless they `#[derive(Drop)]`.\n");
        s.push_str("- Clauses are AnTT: `length xs.now`, not `xs.len()`; `≡`, not `==`; `x <ℤ pos 100` for signed values.\n");
        s.push_str("- Read the `rattle` skill (rattle/skills/rattle/SKILL.md in Rattle's repository) before writing contracts or proofs.\n");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rattle_port_skeleton() {
        let sig = Signature::parse("fn find(items: &[u32], key: u32) -> Option<usize>").unwrap();
        let project = Project {
            dir: PathBuf::from("/tmp/x"),
            manifest: Manifest {
                version: 1,
                unit: "find".into(),
                signature: sig.to_string(),
                types: vec![],
                level: Level::Correct,
                original: Original {
                    lang: "python".into(),
                    path: Some("find.py".into()),
                    function: "find".into(),
                    cmd: None,
                },
                rattle_home: None,
                seed: 1,
                cases: 10,
                lock: None,
            },
        };
        let s = port_source(&project, &sig, None);
        assert!(s.contains("#![targets(\"x86_64-linux\")]"));
        assert!(s.contains("#[total]\npub fn find(items: &[u32], key: u32) -> Option<usize>"));
        assert!(s.contains("ensures { result ≡ specs.find items.now key }"));
        let spec = specs_lib(&sig, Level::Correct);
        assert!(spec.contains("abbrev pub find : List ℕ → ℕ → Option ℕ"));
    }
}
