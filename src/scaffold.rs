//! `bridge`: create the Rattle crate for one unit, with its harness, specs, proofs and TASK.md.

use crate::check::Report;
use crate::harness;
use crate::project::{Level, MANIFEST, Manifest, Original, Project, UnitSpec, relative_to};
use crate::sig::{self, Signature, Ty};
use crate::source;
use anyhow::{Context, Result, bail};
use serde_json::json;
use std::fmt::Write;
use std::path::{Path, PathBuf};

#[derive(Clone)]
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
    /// Port a whole program: the original runs as a process, and `function` names the unit.
    pub program: bool,
    /// The command that runs the original program, when its extension doesn't say.
    pub program_cmd: Option<Vec<String>>,
    /// Argument lists to try generated inputs with (default: none).
    pub program_args: Vec<Vec<String>>,
    /// What the program takes and prints.
    pub shape: crate::program::Shape,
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

/// What a unit's original is, and its signature: shared by `bridge` and `bridge --into`.
struct Resolved {
    lang: String,
    source_text: Option<String>,
    sig: Signature,
    types: Vec<String>,
    program: Option<Vec<String>>,
}

/// A program unit: the command that runs it, and its fixed signature.
fn resolve_program(a: &BridgeArgs) -> Result<Resolved> {
    if a.sig.is_some() || a.original_cmd.is_some() || !a.types.is_empty() {
        bail!(
            "a program's signature is fixed (`{}`): drop --sig, --types and --original-cmd. `--bytes` and `--errors` choose another",
            a.shape.signature(&a.function)
        );
    }
    let (lang, cmd) = match (&a.program_cmd, &a.original) {
        (Some(c), o) => {
            if c.is_empty() {
                bail!("--program-cmd is empty");
            }
            let lang = o.as_deref().and_then(detect_lang).unwrap_or("program");
            (lang.to_string(), c.clone())
        }
        (None, Some(p)) => {
            let lang = detect_lang(p).unwrap_or("program");
            (lang.to_string(), crate::program::command_for(p)?)
        }
        (None, None) => {
            bail!("give the program's file, or the command that runs it with --program-cmd")
        }
    };
    let lang = a.lang.clone().unwrap_or(lang);
    let ok = a
        .function
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && a.function
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !ok {
        bail!(
            "`{}` can't name a Rust function: give the unit a name, as in `bridge FILE --program NAME`",
            a.function
        );
    }
    let sig = Signature::parse_with(&a.shape.signature(&a.function), &[])?.of_program();
    Ok(Resolved {
        lang,
        source_text: None,
        sig,
        types: vec![],
        program: Some(cmd),
    })
}

/// The unit name for a program file with no name given: its stem, as a Rust identifier.
pub fn program_name(path: &Path) -> String {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut name: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
        name.insert_str(0, "program_");
    }
    if matches!(
        name.as_str(),
        "main" | "port" | "fn" | "type" | "match" | "loop" | "mod" | "use"
    ) {
        name.push_str("_program");
    }
    name
}

fn resolve(a: &BridgeArgs) -> Result<Resolved> {
    if a.program {
        return resolve_program(a);
    }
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
            let text = match src {
                Some(src) => crate::objects::as_parameters(s, &lang, src, &mut env)?,
                None => s.clone(),
            };
            let sig = Signature::parse_with(&text, &env)?;
            let types = sig.struct_decls();
            (sig, types)
        }
        (None, Some(src)) => {
            // A Go file's structs may be declared in the rest of its package.
            let all = match (&a.original, lang.as_str()) {
                (Some(p), "go") => crate::native::go_package_source(p, src),
                (Some(p), "c") => crate::native::c_text(p, src, &a.function),
                _ => src.clone(),
            };
            let i = sig::infer(&lang, &all, &a.function, &given)?;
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
    let expected = expected_unit(&lang, &a.function);
    if sig.name != expected && sig.name != format!("{expected}_") {
        bail!(
            "the signature names `{}`, but the port's function for `{}` is `{expected}`",
            sig.name,
            a.function
        );
    }
    Ok(Resolved {
        lang,
        source_text,
        sig,
        types,
        program: None,
    })
}

/// The signature with the bounds that a type parameter needs at a level.
fn at_level(sig: Signature, level: Level) -> Signature {
    if level > Level::Safe {
        sig.with_rattle_bounds(level == Level::Correct)
    } else {
        sig
    }
}

/// Adds a unit to the project in `dir`: its function goes into the same port file, at the
/// project's level, and the harness is rewritten to serve every unit.
pub fn add_unit(dir: &Path, a: BridgeArgs) -> Result<Report> {
    let mut project = Project::load(dir)?;
    let Resolved {
        lang,
        source_text,
        sig,
        types,
        program,
    } = resolve(&a)?;
    let sig = at_level(sig, project.manifest.level);
    if project.all_units().iter().any(|u| u.unit == sig.name) {
        bail!("`{}` is already a unit of {}", sig.name, dir.display());
    }
    // Two units can't give the same struct different fields: the port declares it once.
    let mut known = sig::parse_decls(
        &project
            .all_units()
            .iter()
            .flat_map(|u| u.types.clone())
            .collect::<Vec<_>>(),
    )?;
    // What stands for a type parameter is a unit's own.
    let own = sig::parse_decls(&types)?;
    for d in own.into_iter().filter(|d| d.alias.is_none()) {
        if let Some(k) = known.iter().find(|k| k.name == d.name) {
            if k != &d {
                bail!(
                    "`{}` is declared differently by another unit: `{}` against `{}`",
                    d.name,
                    k.text(),
                    d.text()
                );
            }
        } else {
            known.push(d);
        }
    }
    let original = Original {
        lang: lang.clone(),
        path: a.original.as_ref().map(|p| relative_to(p, dir)),
        function: a.function.clone(),
        cmd: a.original_cmd.clone(),
        args: if program.is_some() {
            a.program_args.clone()
        } else {
            vec![]
        },
        program,
    };
    project.manifest.units.push(UnitSpec {
        unit: sig.name.clone(),
        signature: sig.to_string(),
        types,
        original,
    });
    let level = project.manifest.level;
    let root = project.port_root()?;
    let mut port = std::fs::read_to_string(&root)?;
    let from = original_label(&project, project.manifest.units.len());
    let rust_original = rust_original(&lang, &a.function, source_text.as_deref());
    let rust_original = rust_original.as_deref();
    if !port.ends_with('\n') {
        port.push('\n');
    }
    port.push('\n');
    port = with_import(&port, exact_clone(&sig, &port));
    port.push_str(&struct_items(&sig, level, &port.clone()));
    let traits = trait_items(&sig, &lang, source_text.as_deref(), level, &port);
    port.push_str(&traits);
    let mut sig = sig;
    crate::objects::learn(&mut sig, &port);
    if project.view(project.manifest.units.len()).is_program() {
        if let Some(files) = sig.files() {
            port.push_str(&files_item(level, &files, &from));
        }
        port.push_str(&program_doc(&sig.name, crate::program::Shape::of(&sig)));
    }
    port.push_str(&const_items(&sig, rust_original, &port.clone()));
    port.push_str(&unit_item(level, &sig, rust_original, &from));
    std::fs::write(&root, &port)?;
    let specs = dir.join("specs/Lib.antt");
    if level > Level::Safe && specs.exists() {
        let text = std::fs::read_to_string(&specs)?;
        std::fs::write(&specs, extend_specs(&text, &sig.functions(), level, &port))?;
    }
    project.save()?;
    write_generated(&project, &sig)?;
    let mut text = String::new();
    let _ = writeln!(
        text,
        "Added `{}` to {} ({} units now), at {level}.",
        sig.name,
        dir.display(),
        project.all_units().len()
    );
    let _ = writeln!(text, "  signature  {sig}");
    let _ = writeln!(text, "  port       {}", root.display());
    text.push_str(&type_notes(&a, &lang, &sig, source_text.as_deref()));
    let (lacks, lacks_json) = lacks_note(&a, &lang, source_text.as_deref());
    text.push_str(&lacks);
    if project.manifest.lock.is_some() {
        let _ = writeln!(
            text,
            "\nThe contract now has a new function, so it no longer matches its lock: the user relocks it after review."
        );
    }
    text.push_str(&untracked_note(&project)?);
    let _ = writeln!(
        text,
        "\nNext: rattle-anything record {} --unit {}",
        dir.display(),
        sig.name
    );
    Ok(Report {
        text,
        ok: true,
        json: json!({"dir": dir, "unit": sig.name, "signature": sig.to_string(), "units": project.all_units().len(), "lacks": lacks_json}),
    })
}

/// Ports every top-level function of one file whose signature can be inferred: the first makes
/// the project (or they all join the one in `into`), and each is a unit of the same port. The
/// others are listed with the reason, to bridge one at a time with `--sig`.
/// `sigs`: signatures given for functions whose types can't be inferred, each naming its
/// function's port (`fn rgb_to_hsv(..)`, or `fn counter_bump(..)` for `Counter.bump`).
pub fn bridge_all(a: BridgeArgs, into: Option<PathBuf>, sigs: &[String]) -> Result<Report> {
    let Some(path) = a.original.clone() else {
        bail!("--all needs the original's file: rattle-anything bridge FILE --all");
    };
    if a.program || a.sig.is_some() || a.original_cmd.is_some() {
        bail!(
            "--all ports each function by the signature its source gives, or one --sig per function: it takes no --original-cmd or --program"
        );
    }
    let lang = match &a.lang {
        Some(l) => l.clone(),
        None => detect_lang(&path)
            .with_context(|| format!("can't tell the language of {}: pass --lang", path.display()))?
            .to_string(),
    };
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let names = crate::analyze::functions_in(&lang, &text);
    // Each given signature must name one of the file's functions.
    let mut given: Vec<(String, String)> = Vec::new();
    for s in sigs {
        let name = signature_name(s)
            .with_context(|| format!("can't read the function's name in --sig \"{s}\""))?;
        if !names.iter().any(|n| {
            let e = expected_unit(&lang, n);
            e == name || format!("{e}_") == name
        }) {
            let ports: Vec<String> = names.iter().map(|n| expected_unit(&lang, n)).collect();
            bail!(
                "--sig names `{name}`, which isn't the port of any function in {}: those are {}",
                path.display(),
                ports.join(", ")
            );
        }
        given.push((name, s.clone()));
    }
    if names.is_empty() {
        if text.contains("def main(") || text.contains("fn main(") || text.contains("func main(") {
            bail!(
                "found no top-level functions in {} besides `main`: to port the whole program, bridge it with --program",
                path.display()
            );
        }
        bail!("found no top-level functions in {}", path.display());
    }
    let out = a
        .out
        .clone()
        .unwrap_or_else(|| PathBuf::from("rattle").join(format!("{}-rt", program_name(&path))));
    if let Some(d) = &into
        && !d.join("rattle-anything.json").exists()
    {
        bail!(
            "--into adds to a project that exists, and {} has no rattle-anything.json: to make a new project, pass --out {}",
            d.display(),
            d.display()
        );
    }
    let mut dir = into;
    let mut ported: Vec<String> = Vec::new();
    let mut joined: Vec<String> = Vec::new();
    let mut skipped: Vec<(String, String)> = Vec::new();
    for name in names {
        let mut one = a.clone();
        one.function = name.clone();
        one.out = Some(out.clone());
        one.lang = Some(lang.clone());
        let unit = expected_unit(&lang, &name);
        one.sig = given
            .iter()
            .find(|(n, _)| *n == unit || *n == format!("{unit}_"))
            .map(|(_, s)| s.clone());
        // Resolve first, so that a function that can't be ported leaves nothing behind.
        let sig = match resolve(&one) {
            Ok(r) => r.sig,
            Err(e) => {
                skipped.push((name, first_line(&format!("{e:#}"))));
                continue;
            }
        };
        let made = match &dir {
            Some(d) => add_unit(d, one),
            None => bridge(one),
        };
        match made {
            Ok(_) => {
                dir.get_or_insert_with(|| out.clone());
                ported.push(sig.to_string());
                joined.push(name);
            }
            Err(e) => skipped.push((name, first_line(&format!("{e:#}")))),
        }
    }
    let mut report = String::new();
    let Some(dir) = dir else {
        let _ = writeln!(
            report,
            "Ported none of the {} functions in {}:",
            skipped.len(),
            path.display()
        );
        for (name, why) in &skipped {
            let _ = writeln!(report, "  skipped  {name}: {why}");
        }
        return Ok(Report {
            text: report,
            ok: false,
            json: json!({"ported": ported, "skipped": skipped_json(&skipped)}),
        });
    };
    let _ = writeln!(
        report,
        "Bridged {} of {} functions from {} into {}.",
        ported.len(),
        ported.len() + skipped.len(),
        path.display(),
        dir.display()
    );
    for sig in &ported {
        let _ = writeln!(report, "  ported   {sig}");
    }
    for (name, why) in &skipped {
        let _ = writeln!(report, "  skipped  {name}: {why}");
    }
    if !skipped.is_empty() {
        let _ = writeln!(
            report,
            "\nA skipped function can join later with its signature: rattle-anything bridge {} NAME --sig \"fn ...\" --into {}",
            path.display(),
            dir.display()
        );
    }
    let mut lacks = crate::analyze::lacks_of(&lang, &path, &text, None);
    // Of those that joined, or that one of them calls.
    lacks.retain(|(f, _)| joined.iter().any(|n| n.rsplit('.').next() == Some(f)));
    let (note, lacks_json) = lacks_text(&lacks);
    report.push_str(&note);
    report.push_str(&untracked_note(&Project::load(&dir)?)?);
    let _ = writeln!(
        report,
        "\nNext: rattle-anything record {} (every unit)",
        dir.display()
    );
    Ok(Report {
        text: report,
        ok: true,
        json: json!({"dir": dir, "ported": ported, "skipped": skipped_json(&skipped), "lacks": lacks_json}),
    })
}

/// Which files the lock will say nothing of, while there is time to select them.
fn untracked_note(project: &Project) -> Result<String> {
    let files = crate::dependencies::untracked(project)?;
    if files.is_empty() {
        return Ok(String::new());
    }
    Ok(format!(
        "\nThe original uses or is built with other files: {}. The contract's lock won't cover them unless you \
         select them first: rattle-anything contract track {} --auto\n",
        crate::dependencies::named(&files),
        project.dir.display()
    ))
}

/// The Rust source whose function the port starts from: the original's, or for a method, the
/// method rewritten as a free function.
fn rust_original(lang: &str, function: &str, source: Option<&str>) -> Option<String> {
    let source = source.filter(|_| lang == "rust")?;
    match sig::split_method(function) {
        Some((ty, method)) => sig::rust_method_as_fn(source, ty, method)
            .map(|item| sig::expand_rust_aliases(source, &item)),
        None => Some(source.to_string()),
    }
}

/// The name of the port's function for `function` of a `lang` original. Go's exported names
/// are capitalized, and the port's function is in snake case; a method `Type.m` is `type_m`.
fn expected_unit(lang: &str, function: &str) -> String {
    match (sig::split_method(function), lang) {
        (Some((ty, method)), "go") => sig::method_unit(ty, &crate::native::snake_case(method)),
        (Some((ty, method)), _) => sig::method_unit(ty, method),
        (None, "go") => crate::native::snake_case(function),
        _ => function.to_string(),
    }
}

/// What the inferred signature can't say about the original's types, for bridge to tell.
fn type_notes(a: &BridgeArgs, lang: &str, sig: &Signature, source: Option<&str>) -> String {
    let runes = lang == "go"
        && a.sig.is_none()
        && sig.params.iter().any(|p| {
            matches!(p.ty, Ty::Char) || matches!(&p.ty, Ty::Ref(t) if matches!(**t, Ty::Char))
        });
    let mut out = String::new();
    if let Some(note) = sig.stand_in_note() {
        let _ = writeln!(
            out,
            "\nThis one is generic: {note}. For other cases, bridge it with --types \"type {} = ..\".",
            sig.vars()[0].name
        );
        for note in crate::objects::left_out(sig, lang, source.unwrap_or("")) {
            let _ = writeln!(out, "{note}.");
        }
    }
    if runes {
        out.push_str("\nA Go `rune` parameter is typed `char`, so the recording tries only Unicode scalar values. A rune can be any int32: if the function handles negative values, surrogates (0xD800 to 0xDFFF) or values past 0x10FFFF, bridge it again with --sig and `i32` in place of `char`.\n");
    }
    out
}

/// What the original uses that Rattle has nothing for, as a warning and as JSON. A program is all of its file.
fn lacks_note(a: &BridgeArgs, lang: &str, source: Option<&str>) -> (String, serde_json::Value) {
    let (Some(path), Some(source)) = (&a.original, source) else {
        return (String::new(), json!([]));
    };
    let function = (!a.program).then_some(a.function.as_str());
    let found = crate::analyze::lacks_of(lang, path, source, function);
    lacks_text(&found)
}

fn lacks_text(found: &[(String, Vec<crate::lacks::Lack>)]) -> (String, serde_json::Value) {
    let all: Vec<_> = found
        .iter()
        .map(|(f, lacks)| json!({"function": f, "lacks": lacks}))
        .collect();
    let text = crate::lacks::text(found).map(|t| {
        format!(
            "\nBefore you start: the original uses what Rattle lacks. Decide what the port does about it.\n\n{t}"
        )
    });
    (text.unwrap_or_default(), json!(all))
}

/// `fn NAME(..) -> ..` → NAME.
fn signature_name(sig: &str) -> Option<String> {
    let rest = sig.trim().strip_prefix("fn ")?;
    let name = rest.split(['(', '<']).next()?.trim();
    (!name.is_empty()).then(|| name.to_string())
}

fn first_line(s: &str) -> String {
    s.lines().next().unwrap_or("").to_string()
}

fn skipped_json(skipped: &[(String, String)]) -> serde_json::Value {
    skipped
        .iter()
        .map(|(name, why)| json!({"function": name, "reason": why}))
        .collect()
}

fn original_label(project: &Project, index: usize) -> String {
    origin_label(&project.view(index))
}

pub fn bridge(a: BridgeArgs) -> Result<Report> {
    let Resolved {
        lang,
        source_text,
        sig,
        types,
        program,
    } = resolve(&a)?;
    let sig = at_level(sig, a.level);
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
            args: if program.is_some() {
                a.program_args.clone()
            } else {
                vec![]
            },
            program,
        },
        rattle_home: rattle_home.as_ref().map(|p| p.display().to_string()),
        seed: a.seed,
        cases: a.cases,
        lock: None,
        dependencies: None,
        units: vec![],
    };
    let project = Project {
        dir: dir.clone(),
        manifest,
        sel: 0,
        base: None,
    };
    project.save()?;

    let rust_original = rust_original(&lang, &a.function, source_text.as_deref());
    write_crate(
        &project,
        &sig,
        rust_original.as_deref(),
        source_text.as_deref(),
    )?;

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
    text.push_str(&type_notes(&a, &lang, &sig, source_text.as_deref()));
    let (lacks, lacks_json) = lacks_note(&a, &lang, source_text.as_deref());
    text.push_str(&lacks);
    if project.rattle_home().is_none() {
        let _ = writeln!(
            text,
            "\nThere is no Rattle toolchain, so MODULE.bazel has a placeholder path. Before a Rattle build, run `rattle-anything toolchain install`, or set RATTLE_HOME to the folder of Rattle's repository (with rattle/ and antt/), then `rattle-anything bridge --refresh`."
        );
    }
    text.push_str(&untracked_note(&project)?);
    let _ = writeln!(text, "\nNext: rattle-anything record {}", dir.display());
    Ok(Report {
        text,
        ok: true,
        json: json!({"dir": dir, "signature": sig.to_string(), "level": a.level.name(), "lacks": lacks_json}),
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

fn write_crate(
    project: &Project,
    sig: &Signature,
    rust_original: Option<&str>,
    source_text: Option<&str>,
) -> Result<()> {
    let dir = &project.dir;
    let level = project.manifest.level;
    write_generated(project, sig)?;
    write_new(
        &dir.join(".gitignore"),
        // `.bazelrc` names this machine's Rattle and cache, and the lock follows from it:
        // `bridge --refresh` writes them for whoever builds next.
        "bazel-*\n.bazelrc\nMODULE.bazel.lock\n.rattle-anything/*\n!.rattle-anything/cases*.jsonl\n",
    )?;
    write_new(
        &dir.join(level.file()),
        &port_source(project, sig, rust_original, source_text),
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
    let specs = dir.join("specs/Lib.antt");
    let sigs = project.functions()?;
    let port = std::fs::read_to_string(project.port_root()?).unwrap_or_default();
    if specs.exists() {
        let text = std::fs::read_to_string(&specs)?;
        let new = extend_specs(&text, &sigs, level, &port);
        if new != text {
            std::fs::write(&specs, new)?;
        }
    } else {
        let mut text = specs_lib(sigs.first().unwrap_or(sig), level, &port);
        text = extend_specs(&text, &sigs[1.min(sigs.len())..], level, &port);
        std::fs::write(&specs, text)?;
    }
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
    let files = generated_files(project)?;
    crate::shell::sweep(dir, &files)?;
    for (name, text) in files {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, text)?;
    }
    if let Some(h) = project.rattle_home() {
        std::fs::write(dir.join(".bazelrc"), bazelrc(&h))?;
        if let Ok(v) = std::fs::read_to_string(h.join("rattle/.bazelversion")) {
            std::fs::write(dir.join(".bazelversion"), v)?;
        }
    }
    std::fs::write(dir.join("TASK.md"), task(project, sig))?;
    Ok(())
}

/// The option that lets a build step see Rattle when its folder is under `/tmp`: Bazel gives each
/// step an empty `/tmp` of its own, and a proof then fails for want of a file. The mount shows
/// the folder at its own path, so it changes no file that a step reads.
pub fn tmp_mount(home: &Path) -> Option<String> {
    let home = std::fs::canonicalize(home).ok()?;
    let path = home.to_str()?;
    (home.starts_with("/tmp") && !path.contains(|c: char| c == ':' || c.is_whitespace()))
        .then(|| format!("build --sandbox_add_mount_pair={path}"))
}

fn bazelrc(home: &Path) -> String {
    let mut rc = format!(
        "# Rattle's options for builds outside its repository, such as its toolchain path.\ntry-import {}/rattle/user.bazelrc\n",
        home.display()
    );
    if let Some(cache) = crate::runners::cache_dir()
        .filter(|_| crate::resources::mode() != Some(crate::resources::Mode::Local))
    {
        // Proving the standard library takes minutes, and every port's build needs it. Bazel's
        // disk cache shares those results between ports, keyed by every input, as its own
        // cache does within one.
        let _ = write!(
            rc,
            "\n# Shared by every port, so Rattle's standard library is proved once.\nbuild --disk_cache={}\n",
            cache.join("bazel").display()
        );
    }
    if let Some(mount) = tmp_mount(home) {
        let _ = write!(
            rc,
            "\n# Rattle is under /tmp, which Bazel's sandbox hides.\n{mount}\n"
        );
    }
    rc
}

/// The files that decide what Bazel builds and what the behavior checks run, by path. The gate
/// refuses a project whose files say anything else (`lint::lint_generated`).
pub fn generated_files(project: &Project) -> Result<Vec<(String, String)>> {
    let home = project
        .rattle_home()
        .map(|h| h.join("rattle").display().to_string());
    let module = format!(
        "# Generated by rattle-anything. A Bazel module for one port, outside Rattle's repository.\n\
         module(name = \"rattle_port_{name}\")\n\n\
         bazel_dep(name = \"rattle\")\n\
         local_path_override(\n    module_name = \"rattle\",\n    path = \"{path}\",{note}\n)\n",
        // The crate's first unit names the module, so adding units doesn't rename it.
        name = project
            .all_units()
            .first()
            .map(|u| u.unit.to_lowercase())
            .unwrap_or_default(),
        path = home
            .clone()
            .unwrap_or_else(|| "/path/to/rattle/rattle".into()),
        note = if home.is_none() {
            "  # Set RATTLE_HOME and run `rattle-anything bridge --refresh`."
        } else {
            ""
        }
    );
    // Only the user allows an axiom, in the contract lock.
    let axioms = match &project.manifest.lock {
        Some(l) if !l.axioms.is_empty() => format!(
            "    axioms = [{}],\n",
            l.axioms
                .iter()
                .map(|a| format!("{a:?}"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        _ => String::new(),
    };
    let mut out = vec![
        ("MODULE.bazel".to_string(), module),
        (
            "BUILD.bazel".into(),
            format!(
                "# Generated by rattle-anything.\nload(\"@rattle//bazel:rules.bzl\", \"rattle_library\")\n\n\
                 # The port. Building it checks every proof. `rattle-anything gate` refuses this file if it\n\
                 # says anything else, but for `axioms` that the user allowed in the contract lock, and\n\
                 # `large`, `threads`, `proof_megabytes` and `fuel`, which only give the prover more room.\n\
                 rattle_library(\n    name = \"port\",\n    deps = [\"@rattle//library/std\"],\n{axioms})\n"
            ),
        ),
        (
            "harness/BUILD.bazel".into(),
            "# Generated by rattle-anything.\nload(\"@rattle//bazel:rules.bzl\", \"rattle_binary\")\n\n\
             # Replays recorded cases against //:port. It only feeds inputs and prints results, so it\n\
             # skips proofs to build fast; //:port is proved on its own by `bazel build //:port`.\n\
             rattle_binary(\n    name = \"harness\",\n    deps = [\"//:port\", \"@rattle//library/std\"],\n    proved = False,\n    o3 = True,\n)\n"
                .into(),
        ),
        (
            "harness/src/main.rs".into(),
            harness::rust_units(&project.all_sigs()?, "port", ""),
        ),
    ];
    // For each program unit, a binary in `shell/` that does its reading and printing.
    for i in 0..project.all_units().len() {
        let unit = project.view(i);
        if unit.is_program() {
            out.extend(crate::shell::files(&unit, &axioms)?);
        }
    }
    Ok(out)
}

fn port_source(
    project: &Project,
    sig: &Signature,
    rust_original: Option<&str>,
    source_text: Option<&str>,
) -> String {
    let level = project.manifest.level;
    let from = origin_label(project);
    let mut s = if level == Level::Safe {
        format!(
            "//! Port of `{}` from {from}, in Rattle's Rust dialect. Rattle proves it memory safe\n\
             //! with no contracts; it may still panic. Climb the ladder by renaming this file to\n\
             //! lib.rt (`rattle-anything explain ladder`).\n\n",
            sig.name
        )
    } else {
        format!(
            "//! Port of `{}` from {from}, at {level}: {}.\n\n#![targets(\"x86_64-linux\")]\n\n",
            sig.name,
            level.claim()
        )
    };
    s.push_str(exact_clone(sig, ""));
    s.push_str(&struct_items(sig, level, ""));
    let traits = trait_items(sig, &project.manifest.original.lang, source_text, level, "");
    s.push_str(&traits);
    let mut sig = sig.clone();
    crate::objects::learn(&mut sig, &traits);
    let sig = &sig;
    if project.is_program() {
        if let Some(files) = sig.files() {
            s.push_str(&files_item(level, &files, &from));
        }
        s.push_str(&program_doc(&sig.name, crate::program::Shape::of(sig)));
    }
    s.push_str(&const_items(sig, rust_original, ""));
    s.push_str(&unit_item(level, sig, rust_original, &from));
    s
}

/// The import that a signature's bounds need, unless `existing` has it.
fn exact_clone(sig: &Signature, existing: &str) -> &'static str {
    const IMPORT: &str = "use std::clone::ExactClone;\n\n";
    let named = sig.angle().contains("ExactClone");
    if named && !existing.contains(IMPORT.trim_end()) {
        IMPORT
    } else {
        ""
    }
}

/// A port with an import after its inner attributes and doc comments.
fn with_import(port: &str, import: &str) -> String {
    if import.is_empty() {
        return port.to_string();
    }
    let mut at = 0;
    for line in port.split_inclusive('\n') {
        let t = line.trim();
        if t.starts_with("//!") || t.starts_with("#![") || t.is_empty() {
            at += line.len();
        } else {
            break;
        }
    }
    format!("{}{import}{}", &port[..at], &port[at..])
}

/// The Rust original's top-level consts that the unit's copied function uses, directly or
/// through another const, in the original's order, leaving out those that `existing` (the
/// port's text) already declares.
fn const_items(sig: &Signature, rust_original: Option<&str>, existing: &str) -> String {
    let Some(src) = rust_original else {
        return String::new();
    };
    let Some(f) = source::find_fn(src, &sig.name) else {
        return String::new();
    };
    let consts = sig::rust_consts(src);
    let declared: Vec<String> = sig::rust_consts(existing)
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    let mut used = source::mask(&src[f.item_start..=f.body_close]);
    let mut picked = vec![false; consts.len()];
    loop {
        let mut grew = false;
        for (i, (name, text)) in consts.iter().enumerate() {
            if !picked[i] && sig::uses_name(&used, name) {
                picked[i] = true;
                used.push('\n');
                used.push_str(&source::mask(text));
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    let mut s = String::new();
    for (i, (name, text)) in consts.iter().enumerate() {
        if picked[i] && !declared.contains(name) {
            s.push_str(&sig::expand_rust_aliases(src, text));
            s.push('\n');
        }
    }
    if !s.is_empty() {
        s.push('\n');
    }
    s
}

/// The function that says which files a program reads, with its doc comment.
fn files_item(level: Level, files: &Signature, from: &str) -> String {
    format!(
        "/// Which files the program reads, in this order, by its arguments. `-` is stdin, which is\n\
         /// read only if it is asked for. A file that is really called `-` is `./-`.\n{}\n",
        unit_item(level, files, None, from)
    )
}

/// The doc comment over a program unit's function.
fn program_doc(name: &str, shape: crate::program::Shape) -> String {
    if shape.files {
        return format!(
            "/// The program as a function. `files` are those that `{name}_files` names, in its order: each\n\
             /// name with what the file holds, or with Linux's number for why it can't be read (2: there is\n\
             /// none, 13: not allowed, 21: it is a folder). `args` are the arguments after the program's\n\
             /// name. Return what it prints on stdout, what it prints on stderr, and its exit status.\n\
             /// `shell/{name}/` (generated) does the reading and printing around it.\n"
        );
    }
    let errors = if shape.errors {
        ", what it prints on stderr,"
    } else {
        ""
    };
    format!(
        "/// The program as a function. `input` is everything on stdin and `args` the arguments\n\
         /// after the program's name; return what it prints on stdout{errors} and its exit status.\n\
         /// `shell/{name}/` (generated) does the reading and printing around it.\n"
    )
}

fn origin_label(project: &Project) -> String {
    project
        .manifest
        .original
        .path
        .clone()
        .unwrap_or_else(|| "the original command".into())
}

/// A copied function made `pub`, whatever visibility it had: `pub(crate) const fn` becomes
/// `pub const fn`.
fn public(item: &str, name: &str) -> String {
    let code = source::mask(item);
    let Some(at) = code.find(&format!("fn {name}")) else {
        return item.to_string();
    };
    let line = code[..at].rfind('\n').map_or(0, |i| i + 1);
    let mut start = at;
    // Back over what may stand between the visibility and `fn`.
    loop {
        let before = code[line..start].trim_end();
        let Some(q) = ["const", "async", "unsafe"]
            .iter()
            .find(|q| before.ends_with(**q))
        else {
            break;
        };
        start = line + before.len() - q.len();
    }
    let before = &code[line..start];
    let from = match source::find_word(before, "pub", 0) {
        Some(p) => line + p,
        None => start,
    };
    format!("{}pub {}", &item[..from], &item[start..])
}

/// The level's mark on a function.
fn mark(level: Level) -> &'static str {
    match level {
        Level::Safe => "",
        Level::PanicFree => "#[never_panics]",
        _ => "#[total]",
    }
}

/// The original's traits that the signature's type parameters have, with their impls.
fn trait_items(
    sig: &Signature,
    lang: &str,
    source_text: Option<&str>,
    level: Level,
    existing: &str,
) -> String {
    let env = sig::parse_decls(&sig.struct_decls()).unwrap_or_default();
    let contracts = level == Level::Correct;
    crate::objects::port_items(
        sig,
        lang,
        source_text,
        &env,
        mark(level),
        contracts,
        existing,
    )
}

/// One unit's function in the port: copied from a Rust original, or a `todo!` stub, with the
/// level's mark and, at L3, an `ensures` that names the spec.
fn unit_item(level: Level, sig: &Signature, rust_original: Option<&str>, from: &str) -> String {
    let original_item = rust_original.and_then(|src| {
        let f = source::find_fn(src, &sig.name)?;
        // The port doesn't declare the original's type aliases, so they are spelled out.
        Some((
            sig::expand_rust_aliases(src, &src[f.body_open..=f.body_close]),
            sig::expand_rust_aliases(src, &src[f.item_start..=f.body_close]),
        ))
    });
    let mut s = String::new();
    if level == Level::Safe {
        match original_item {
            // One that takes trait objects is generic in the port.
            Some((body, item)) if source::find_word(&item, "dyn", 0).is_some() => {
                let _ = writeln!(s, "pub {sig} {body}");
            }
            Some((_, item)) => {
                s.push_str(&public(&item, &sig.name));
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
    let _ = writeln!(s, "{}", mark(level));
    let _ = writeln!(s, "pub {sig}");
    let outs = outputs(sig);
    if level == Level::Correct && !outs.is_empty() {
        let of: Vec<String> = sig.members().into_iter().map(|m| m.clause).collect();
        let call = format!(
            "specs.{} {}",
            sig.name,
            [of, sig.clause_args()].concat().join(" ")
        );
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

/// What a call gives back, as clauses name it, and its type there: `result` unless the function
/// returns `()`, then `v.new` for each `&mut` parameter.
fn outputs(sig: &Signature) -> Vec<(String, String)> {
    let mut outs = Vec::new();
    if sig.ret != Ty::Unit {
        outs.push(("result".to_string(), sig.port_ret().antt()));
    }
    for p in sig.port_params().iter().filter(|p| p.mutable) {
        outs.push((format!("{}.new", p.name), p.ty.antt()));
    }
    outs
}

/// The structs a signature names, declared with public fields, leaving out those that
/// `existing` (the port's text) already declares. In plain Rattle a type is linear unless it
/// derives `Drop`; plain data should drop like it does in the original.
fn struct_items(sig: &Signature, level: Level, existing: &str) -> String {
    let mut found = Vec::new();
    for p in &sig.params {
        p.ty.collect_structs(&mut found);
    }
    sig.ret.collect_structs(&mut found);
    let declared: Vec<String> = sig::parse_structs(existing)
        .into_iter()
        .map(|d| d.name)
        .collect();
    let mut s = String::new();
    for ty in found {
        let (Ty::Struct { name, .. } | Ty::Enum { name, .. }) = &ty else {
            continue;
        };
        if declared.contains(name) {
            continue;
        }
        if level > Level::Safe {
            s.push_str("#[derive(Drop)]\n");
        }
        match &ty {
            Ty::Struct { fields, .. } => {
                let _ = writeln!(s, "pub struct {name} {{");
                for (f, t) in fields {
                    let _ = writeln!(s, "    pub {f}: {t},");
                }
            }
            Ty::Enum { variants, .. } => {
                let _ = writeln!(s, "pub enum {name} {{");
                for v in variants {
                    let _ = writeln!(s, "    {},", v.decl(""));
                }
            }
            _ => {}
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

fn specs_lib(sig: &Signature, level: Level, port: &str) -> String {
    let mut s = String::from(
        "-- The vocabulary of the port's contracts, in AnTT. Contracts name it as `specs.NAME`.\n",
    );
    s.push_str(ANTT_IMPORTS);
    let (imports, todo) = spec_todo(sig, level, "", port);
    for line in imports {
        s.push_str(&line);
        s.push('\n');
    }
    s.push('\n');
    s.push_str(&todo);
    s
}

/// Names that the specs' prelude import already has, so a port's type can't bring them in.
const PRELUDE_NAMES: &[&str] = &[
    "Bool", "Err", "List", "None", "Ok", "Option", "Result", "Some", "false", "true",
];

/// The `from` lines for a spec of `sig` that `existing` lacks (the port's structs, and the
/// comparisons on ℤ that the prelude leaves out), and at L3 the commented-out spec to fill in.
/// AnTT wants every `from` line above the first declaration: see [`insert_imports`].
fn spec_todo(sig: &Signature, level: Level, existing: &str, port: &str) -> (Vec<String>, String) {
    let mut sig = sig.clone();
    crate::objects::learn(&mut sig, port);
    let sig = &sig;
    let mut s = String::new();
    let mut imports = Vec::new();
    let outs = outputs(sig);
    let mut prelude = Vec::new();
    let mut structs = Vec::new();
    for p in &sig.params {
        p.ty.antt_imports(&mut prelude, &mut structs);
    }
    sig.ret.antt_imports(&mut prelude, &mut structs);
    let imported = |module: &str, n: &str| {
        let head = format!("from {module} use");
        existing
            .lines()
            .any(|l| l.starts_with(&head) && l.split([' ', ',']).any(|w| w == n))
    };
    // A spec matches on an enum's variants, so they come in with it. A variant name that two
    // enums share, or that the prelude has, would be ambiguous: the spec writer imports it.
    let mut enums = Vec::new();
    for p in &sig.params {
        p.ty.enums(&mut enums);
    }
    sig.ret.enums(&mut enums);
    let all: Vec<&String> = enums.iter().flat_map(|(_, vs)| vs).collect();
    for v in &all {
        let shared = all.iter().filter(|w| w == &v).count() > 1;
        let taken = PRELUDE_NAMES.contains(&v.as_str()) || structs.contains(*v);
        if !shared && !taken {
            structs.push((*v).clone());
        }
    }
    // A variant that has its struct's name takes it, and the type is `Square-Type`.
    let both: Vec<String> = all
        .iter()
        .filter(|v| structs.contains(**v) && !enums.iter().any(|(n, _)| n == **v))
        .filter(|v| crate::objects::is_kind(sig, v))
        .map(|v| format!("{v}-Type"))
        .collect();
    structs.extend(both);
    structs.sort();
    structs.dedup();
    structs.retain(|n| !imported("Rattle.port.types", n));
    if !structs.is_empty() {
        imports.push(format!("from Rattle.port.types use {}", structs.join(", ")));
    }
    let signed = sig.ret.contains_signed() || sig.params.iter().any(|p| p.ty.contains_signed());
    let ordered = sig.members().iter().any(|m| m.ty.contains("Ordering"));
    if level == Level::Correct && ordered && !imported(ORDERINGS, "Ordering") {
        imports.push(format!("from {ORDERINGS} use {ORDERING_NAMES}"));
    }
    if level == Level::Correct && signed && !imported(INTEGERS, "ltb_ℤ") {
        imports.push(format!("from {INTEGERS} use {INTEGER_NAMES}"));
    }
    if level == Level::Correct {
        s.push_str(&crate::objects::spec_todos(sig, port, existing));
    }
    if level == Level::Correct && !outs.is_empty() {
        let members = sig.members();
        let mut tys: Vec<String> = sig
            .vars()
            .iter()
            .map(|v| format!("{{{} : Type 𝓁}}", v.name))
            .chain(members.iter().map(|m| format!("({})", m.ty)))
            .chain(sig.port_params().iter().map(|p| p.ty.antt()))
            .collect();
        let level = if sig.vars().is_empty() { "" } else { " {𝓁}" };
        let out = outs
            .iter()
            .map(|(_, a)| {
                let a = a.clone();
                if outs.len() > 1 && a.contains(' ') {
                    format!("({a})")
                } else {
                    a
                }
            })
            .collect::<Vec<_>>()
            .join(" × ");
        tys.push(out);
        let args: Vec<String> = members
            .iter()
            .map(|m| m.name.clone())
            .chain(sig.params.iter().map(|p| p.name.clone()))
            .collect();
        let _ = writeln!(
            s,
            "-- TODO: say what `{name}` returns, as plainly as the original does it. This is the claim\n\
             -- that the proof checks, so keep it independent of the port's algorithm. Write\n\
             -- `abbrev pub` so that clauses can name it and tactics see inside, also when it recurs.\n\
             -- Uncomment once it has a body:\n\
             --\n\
             -- abbrev pub {name}{level} : {ty}\n\
             -- {name} {args} = ?",
            name = sig.name,
            ty = tys.join(" → "),
            args = args.join(" "),
        );
        if sig.contains_f64() {
            s.push_str("--\n-- Floats: the default tactic doesn't know `Float`. See the Floats section of the rattle\n-- skill's references/lemmas.md, and rattle/tests/programs/quadratic/roots.\n");
        }
    }
    (imports, s)
}

/// How two values of an ordered type parameter compare.
const ORDERINGS: &str = "Rattle.core.specs.cmp";
const ORDERING_NAMES: &str = "Ordering, is_eq, is_le, is_lt";

/// Where ℤ's Boolean comparisons, division and remainder live: the prelude has only `+ - *`
/// and the comparisons that are types.
const INTEGERS: &str = "RattleIntegers.Integer";
const INTEGER_NAMES: &str = "eqb_ℤ, leb_ℤ, ltb_ℤ, magnitude, neg_ℤ, ◌%ℤ◌, ◌/ℤ◌";

/// `text` (a specs file) with what each of `sigs` needs at `level` and lacks: its imports in
/// the header, and its commented-out spec at the end unless the file mentions one already.
fn extend_specs(text: &str, sigs: &[Signature], level: Level, port: &str) -> String {
    let mut text = text.to_string();
    for sig in sigs {
        let (imports, todo) = spec_todo(sig, level, &text, port);
        text = insert_imports(&text, &imports);
        let mentioned = text.contains(&format!("abbrev pub {} ", sig.name));
        if !todo.is_empty() && !mentioned {
            if !text.ends_with('\n') {
                text.push('\n');
            }
            text.push('\n');
            text.push_str(&todo);
        }
    }
    text
}

/// `text` with `lines` placed after its last `from`/`use` line (and that line's indented
/// continuation), above every declaration, as AnTT requires.
fn insert_imports(text: &str, lines: &[String]) -> String {
    if lines.is_empty() {
        return text.to_string();
    }
    let all: Vec<&str> = text.lines().collect();
    let mut at = 0;
    for (i, l) in all.iter().enumerate() {
        let t = l.trim_start();
        let import = t.starts_with("from ") || t.starts_with("use ") || t.starts_with("pub from ");
        if import || (l.starts_with(' ') && at == i && i > 0) {
            at = i + 1;
        } else if !(t.is_empty() || t.starts_with("--")) {
            break;
        }
    }
    let mut out = String::new();
    for l in &all[..at] {
        out.push_str(l);
        out.push('\n');
    }
    for l in lines {
        out.push_str(l);
        out.push('\n');
    }
    for l in &all[at..] {
        out.push_str(l);
        out.push('\n');
    }
    out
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
    let mut sig = project.sig().ok();
    let port = project
        .port_root()
        .and_then(|p| Ok(std::fs::read_to_string(p)?));
    if let (Some(sig), Ok(port)) = (&mut sig, port) {
        crate::objects::learn(sig, &port);
    }
    let vars = sig.as_ref().is_some_and(|s| !s.vars().is_empty());
    // A generic function takes its generics first, and a spec what the bounds give it.
    let (of, given, g) = if vars {
        ("(g : _) → ", "{𝓁, _} g", " g")
    } else {
        ("", "{𝓁, _}", "")
    };
    let members: String = sig
        .iter()
        .flat_map(|s| s.members())
        .map(|m| format!(" g.{}", m.clause))
        .collect();
    format!(
        "from RattleGenerated.Prelude use ThisTarget\nmod invariants ⦃this_target : ThisTarget⦄ where\n\n\
         {ANTT_IMPORTS}\n\
         -- Every loop needs an invariant here, and a `while` or `loop` in total code a measure too.\n\
         -- A loop is named after its `for` variable, or the first variable of its condition. Label\n\
         -- loops ('scan: while) to choose the name. The record shares the function's name, so the\n\
         -- spec comes in under another. For example:\n\
         --\n\
         -- from Rattle.port.crate.given use {unit}-given\n\
         -- from Rattle.port.specs use {unit} as {unit}-spec\n\
         --\n\
         -- abbrev pub {unit} {{𝓁}} : {of}{unit}-given {given}\n\
         -- {unit}{g} = record {{\n\
         --   -- `for x in xs`: what is done, with the spec of what is left, gives the whole. A\n\
         --   -- counter's bound lets the tactic see that its `+ 1` doesn't overflow.\n\
         --   loop-x = λ now. (now.n + {unit}-spec{members} now.x-iterator ≡ {unit}-spec{members} now.xs.now)\n\
         --     × (now.n + length now.x-iterator ≤ length now.xs.now);\n\
         --   -- `while i < xs.len()`: a bound, and a measure that falls.\n\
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
    let units = project.all_units();
    if units.len() > 1 {
        let names: Vec<String> = units.iter().map(|u| format!("`{}`", u.unit)).collect();
        let _ = writeln!(s, "# Port {} to Rattle at {level}\n", names.join(", "));
        let _ = writeln!(s, "- Claim when done: {}, for every unit", level.claim());
        let _ = writeln!(
            s,
            "- Write the port in `{file}`, one `pub fn` for each unit. Don't edit `harness/` or the BUILD files.\n"
        );
        s.push_str("## Units\n\n");
        for u in &units {
            let from = u
                .original
                .path
                .clone()
                .or_else(|| u.original.cmd.as_ref().map(|c| c.join(" ")))
                .unwrap_or_default();
            let _ = writeln!(
                s,
                "- `{}`: `{}`, from `{from}` ({})",
                u.unit, u.signature, u.original.lang
            );
            let note = project.functions().ok().and_then(|sigs| {
                sigs.iter()
                    .find(|g| g.name == u.unit)
                    .and_then(|g| g.stand_in_note())
            });
            if let Some(note) = note {
                let _ = writeln!(s, "  - Generic: {note}.");
            }
        }
        s.push_str("\nEach command below works on every unit; add `--unit NAME` for one.\n\n");
    } else {
        let _ = writeln!(s, "# Port `{}` to Rattle at {level}\n", sig.name);
        if let Some(cmd) = &m.original.program {
            let _ = writeln!(
                s,
                "- Original: the program `{original}` ({}), run as `{}`",
                m.original.lang,
                cmd.join(" ").replace("{original}", &original)
            );
        } else if let Some((ty, method)) = sig::split_method(&m.original.function) {
            let _ = writeln!(
                s,
                "- Original: `{original}` ({}), method `{method}` of `{ty}`. Its receiver is the port's first parameter (a `&mut` one if the method changes it, compared after the call)",
                m.original.lang
            );
        } else {
            let _ = writeln!(
                s,
                "- Original: `{original}` ({}), function `{}`",
                m.original.lang, m.original.function
            );
        }
        let _ = writeln!(s, "- Signature: `{sig}`");
        if let Some(note) = sig.stand_in_note() {
            let _ = writeln!(s, "- Generic: {note}.");
        }
        let _ = writeln!(s, "- Claim when done: {}", level.claim());
        let _ = writeln!(
            s,
            "- Write the port in `{file}`. Don't edit `harness/` or the BUILD files.\n"
        );
    }
    if project
        .all_units()
        .iter()
        .any(|u| u.original.program.is_some())
    {
        s.push_str("## A whole program\n\n");
        s.push_str("- Each case gives the original program its stdin and arguments and records what it prints on stdout and its exit status. What it prints on stderr counts only if the signature returns it: `(stdout, stderr, status)`.\n");
        s.push_str("- Port it as the function in the signature: `input` is all of stdin, `args` the arguments after the program's name. Keep reading and printing out of it.\n");
        s.push_str("- `shell/NAME/` is generated: it reads stdin, calls the function and prints. `diff` and `gate` run it on the recorded cases too.\n");
        s.push_str("- From L1 up, Rattle proves the shell with the port, if the port has no `requires`. With the clause `ensures { result ≡ specs.NAME input.now args.now }` the proof says what the whole program prints. The shell follows the port's clauses, so run `rattle-anything bridge --refresh .` after you change them.\n");
        if project
            .all_sigs()
            .is_ok_and(|s| s.iter().any(|s| s.reads_files))
        {
            s.push_str("- With `files`, each case also has a folder of files, some of them missing (error 2) or folders (error 21). The port has two functions: `NAME_files` says which files the program reads, by its arguments alone (`-` is stdin), and `NAME` gets those, in that order, with what they hold. The proof then needs a second clause, `ensures { result ≡ specs.NAME_files args.now }`. Every file is read before anything is printed, so this fits no program that must answer before its input ends.\n");
            s.push_str("- Name the files in the argument lists: with `--args \"-n the a.txt b.txt\"`, each case has an `a.txt` and a `b.txt`. In `record --inputs`, the first item is an object: `[{\"-\": \"stdin\", \"a.txt\": \"text\", \"dir\": {\"err\": 21}}, [args...]]`.\n");
        }
        s.push_str("- A crash in the original is behavior to match: a Python traceback is status 1 with what was printed before it, a Rust panic status 101. Only a signal or a timeout leaves a case out.\n");
        s.push_str("- Give the argument lists that matter with `bridge --args \"-l -w\"` (repeat it), and real inputs with `record --inputs FILE`: one JSON array `[stdin, [args...]]` per line.\n\n");
    }
    s.push_str("## The loop\n\n```sh\n");
    let _ = writeln!(
        s,
        "rattle-anything record .            # once: ground truth from the original"
    );
    let _ = writeln!(
        s,
        "rattle-anything bugs .              # where the original goes wrong: show the user, who decides what the port does"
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
            "rattle-anything goals .             # what Rattle can't prove yet; --function NAME shows the facts"
        );
    }
    let _ = writeln!(
        s,
        "rattle-anything diff .              # through Rattle's own build"
    );
    if level > Level::Safe {
        let _ = writeln!(
            s,
            "rattle-anything contract review .   # the contract in plain words, which you write above each clause"
        );
        let _ = writeln!(
            s,
            "rattle-anything contract lock .     # the user reads that review and the original, then locks them"
        );
    }
    if level == Level::Correct {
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
    s.push_str("- Don't edit the spec, the contract or the original after `contract lock`, or the lock itself. The gate compares them with the lock, and only the user relocks.\n");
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
        s.push_str("- In a spec's body, test signed values with `ltb_ℤ`, `leb_ℤ`, `eqb_ℤ` (from `RattleIntegers.Integer`), which give a `Bool` for `cond`; `<ℤ` is a type, for clauses and proofs.\n");
        s.push_str("- Read the `rattle` skill (skills/rattle/SKILL.md in Rattle's folder, which `rattle-anything toolchain status` names) before writing contracts or proofs.\n");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specs_import_enum_variants() {
        let env = sig::parse_decls(&[
            "enum Dir { Up, Down }".to_string(),
            "enum Pick { Up, Some, Left }".to_string(),
        ])
        .unwrap();
        let sig = Signature::parse_with("fn f(d: &Dir, p: &Pick) -> Dir", &env).unwrap();
        let (imports, _) = spec_todo(&sig, Level::Correct, "", "");
        // `Up` is in both enums and `Some` is the prelude's, so neither comes in.
        assert_eq!(
            imports[0],
            "from Rattle.port.types use Dir, Down, Left, Pick"
        );
    }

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
                    program: None,
                    args: vec![],
                },
                rattle_home: None,
                seed: 1,
                cases: 10,
                lock: None,
                dependencies: None,
                units: vec![],
            },
            sel: 0,
            base: None,
        };
        let s = port_source(&project, &sig, None, None);
        assert!(s.contains("#![targets(\"x86_64-linux\")]"));
        assert!(s.contains("#[total]\npub fn find(items: &[u32], key: u32) -> Option<usize>"));
        assert!(s.contains("ensures { result ≡ specs.find items.now key }"));
        let spec = specs_lib(&sig, Level::Correct, "");
        assert!(spec.contains("abbrev pub find : List ℕ → ℕ → Option ℕ"));
    }

    #[test]
    fn imports_go_above_the_first_declaration() {
        let text = "-- about\nfrom A use b,\n    c\nuse D\n\nabbrev pub f : ℕ\nf = 1\n";
        let out = insert_imports(text, &["from E use g".to_string()]);
        assert_eq!(
            out,
            "-- about\nfrom A use b,\n    c\nuse D\nfrom E use g\n\nabbrev pub f : ℕ\nf = 1\n"
        );
        let sig = Signature::parse("fn neg(x: i32) -> i32").unwrap();
        let once = extend_specs(text, std::slice::from_ref(&sig), Level::Correct, "");
        assert!(once.contains("from RattleIntegers.Integer use eqb_ℤ"));
        assert!(once.contains("-- abbrev pub neg : ℤ → ℤ"));
        assert_eq!(extend_specs(&once, &[sig], Level::Correct, ""), once);
    }
}
