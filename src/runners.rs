//! Builds the harness for each side: the original (Python, JS/TS, Rust or any command) and the
//! port (Rattle through Bazel, a rustc preview, or any command).

use crate::harness;
use crate::project::Project;
use crate::reach::{self, Map, Places};
use crate::runner::Harness;
use crate::sig::Signature;
use crate::source;
use crate::strip;
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn which(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let p = dir.join(program);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn types_json(sig: &Signature) -> (String, String) {
    // A `&mut` parameter is marked, so the harness answers with its final value too.
    let types: Vec<_> = sig
        .params
        .iter()
        .map(|p| {
            let mut d = p.ty.descriptor();
            if p.mutable {
                d["mut"] = serde_json::Value::Bool(true);
            }
            d
        })
        .collect();
    (
        serde_json::to_string(&types).unwrap(),
        serde_json::to_string(&sig.ret.descriptor()).unwrap(),
    )
}

pub fn original(project: &Project) -> Result<Harness> {
    let mut h = original_harness(project, &project.state().join("harness"))?;
    h.impatient = true;
    Ok(h)
}

/// Set for a watched harness that should also say which lines each case went through.
pub const FOLLOW: &str = "RATTLE_ANYTHING_FOLLOW";

/// The original again, now telling what its answers don't show, as notes.
pub struct Watched {
    pub harness: Harness,
    /// What that can't see, for a person.
    pub blind: String,
    /// How it says which of its lines ran.
    pub map: Map,
    /// Where each line's code is, for a C original.
    pub places: Places,
}

pub fn watched(project: &Project) -> Result<Watched> {
    let sig = project.sig()?;
    let o = &project.manifest.original;
    let dir = project.state().join("harness");
    std::fs::create_dir_all(&dir)?;
    let path = project.original_path();
    let built_in = o.program.is_none() && o.cmd.is_none();
    let mut blind = match o.lang.as_str() {
        _ if o.program.is_some() => {
            "An error exit counts as an answer, unless the program printed that it crashed."
        }
        _ if o.cmd.is_some() => "It runs by your own command, so nothing watches it from inside.",
        "python" => {
            "Python's integers don't overflow, so only answers that don't fit the port's types show here."
        }
        "typescript" | "javascript" => {
            "Numbers past 2^53 are rounded in JavaScript. That shows here only in answers, not in between."
        }
        "rust" => {
            "The original is built with overflow checks. In a release build, the same numbers wrap around with no panic."
        }
        _ => "",
    }
    .to_string();
    let mut h = original(project)?;
    let mut map = Map::None;
    let mut places = Places::new();
    if let (true, Some(path)) = (built_in, path) {
        let path = std::fs::canonicalize(&path)?;
        let built = match o.lang.as_str() {
            "c" => crate::native::build_c_watched(
                &sig,
                &o.function,
                &path,
                &dir.join(format!("original-c-{}-watched", sig.name)),
            )
            .map(|(bin, cc)| {
                (map, places) =
                    reach::blocks(&bin, "main", &path, None).unwrap_or((Map::Told, Places::new()));
                (
                    bin,
                    if cc == "clang" {
                        "Reading memory that was never set shows only when it changes the answer."
                    } else {
                        "Unsigned numbers that wrap around show only with Clang and its sanitizers (`libclang-rt-dev` on Ubuntu). Reading memory that was never set shows only when it changes the answer."
                    },
                )
            }),
            "go" => {
                let dir = dir.join(format!("original-go-{}-watched", sig.name));
                crate::native::build_go(&sig, &o.function, &path, &dir, true).map(|bin| {
                    let list = std::fs::read_to_string(dir.join("blocks")).unwrap_or_default();
                    map = reach::go_blocks(&list, &path);
                    (bin, "")
                })
            }
            // Without it, the original runs as it is, and doesn't say which lines ran.
            "rust" => rust_watched(
                &sig,
                &o.function,
                &path,
                &dir.join(format!("original-rs-{}-watched", sig.name)),
            )
            .map(|(bin, blocks)| {
                map = blocks;
                (
                    bin,
                    "The original is built with overflow checks. In a release build, the same numbers wrap around with no panic.",
                )
            }),
            "python" | "typescript" | "javascript" => {
                map = Map::Told;
                Err(anyhow::anyhow!(""))
            }
            _ => Err(anyhow::anyhow!("")),
        };
        match built {
            Ok((bin, note)) => {
                h.program = std::fs::canonicalize(bin)?.display().to_string();
                blind = note.into();
            }
            Err(e) if matches!(o.lang.as_str(), "c" | "go") => {
                blind = format!(
                    "**Numbers that wrap around{} don't show here**, since the watched build failed: {}",
                    if o.lang == "c" {
                        " and memory errors"
                    } else {
                        ""
                    },
                    crate::runner::tail(&format!("{e:#}"), 4)
                );
            }
            Err(_) => {}
        }
    }
    // Another program would look up the line for each report, which takes far longer than the case.
    let asan = if places.is_empty() {
        "detect_leaks=0:hard_rss_limit_mb=4096"
    } else {
        "detect_leaks=0:hard_rss_limit_mb=4096:symbolize=0"
    };
    h.env = [
        ("RATTLE_ANYTHING_WATCH", "1"),
        ("ASAN_OPTIONS", asan),
        ("UBSAN_OPTIONS", "print_stacktrace=0"),
    ]
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .to_vec();
    Ok(Watched {
        harness: h,
        blind,
        map,
        places,
    })
}

/// How a Rust original is built so that it counts which of its blocks run.
pub const RUST_COVER: &[&str] = &[
    "-g",
    "-Cpasses=sancov-module",
    "-Cllvm-args=-sanitizer-coverage-level=3",
    "-Cllvm-args=-sanitizer-coverage-inline-8bit-counters",
    "-Cllvm-args=-sanitizer-coverage-pc-table",
    "-Cllvm-args=-sanitizer-coverage-prune-blocks=0",
];

const RUST_WENT: &str = include_str!("watch/cover.rs");

fn rust_watched(
    sig: &Signature,
    function: &str,
    path: &Path,
    dir: &Path,
) -> Result<(PathBuf, Map)> {
    let bin = std::fs::canonicalize(build_rust_original(sig, function, path, dir, true)?)?;
    // It says where its blocks are, and the disassembly says which lines those have.
    let starts = block_starts(&bin)?;
    let dir = std::fs::canonicalize(dir)?;
    let copy = [
        Some(dir.join("original.rs")),
        crate::package::copy_of(path, &dir),
    ];
    let map = copy
        .iter()
        .flatten()
        .filter(|p| p.is_file())
        .find_map(|p| reach::blocks(&bin, "rattle_anything_base", p, Some(&starts)))
        .map_or(Map::Told, |(map, _)| map);
    Ok((bin, map))
}

/// A second implementation of what the original does: `FILE`, `FILE:FUNCTION` or `cmd:COMMAND`.
pub fn second(project: &Project, given: &str) -> Result<Harness> {
    let mut other = project.clone();
    let o = &mut other.manifest.original;
    if let Some(cmd) = given.strip_prefix("cmd:") {
        let words: Vec<String> = cmd.split_whitespace().map(String::from).collect();
        o.path = None;
        if o.program.is_some() {
            o.program = Some(words);
        } else {
            o.cmd = Some(words);
        }
    } else {
        let (file, function) = match given.rsplit_once(':') {
            // Not the colon of `C:\a.c`.
            Some((f, name)) if !name.contains(['/', '\\']) && !Path::new(given).exists() => {
                (f, Some(name))
            }
            _ => (given, None),
        };
        let path = std::fs::canonicalize(file)
            .with_context(|| format!("the second implementation {file} is missing"))?;
        if o.program.is_some() {
            o.program = Some(crate::program::command_for(&path)?);
        } else {
            o.lang = crate::scaffold::detect_lang(&path)
                .with_context(|| format!("can't tell the language of {file}. Give a command that speaks the wire format instead: `--against \"cmd:...\"`"))?
                .to_string();
            o.cmd = None;
            if let Some(name) = function {
                o.function = name.to_string();
            }
        }
        o.path = Some(path.display().to_string());
    }
    let dir = project.state().join("harness").join("second");
    let mut h = original_harness(&other, &dir).context("running the second implementation")?;
    h.impatient = true;
    Ok(h)
}

fn original_harness(project: &Project, dir: &Path) -> Result<Harness> {
    let sig = project.sig()?;
    let o = &project.manifest.original;
    std::fs::create_dir_all(dir)?;
    if let Some(words) = &o.program {
        return program_original(project, words, dir);
    }
    if let Some(cmd) = &o.cmd {
        let (program, args) = cmd.split_first().context("empty original command")?;
        let mut h = Harness::new(program.clone(), args.to_vec());
        h.cwd = Some(project.dir.clone());
        return Ok(h);
    }
    let path = project
        .original_path()
        .context("the manifest names no original file or command")?;
    let path = std::fs::canonicalize(&path)
        .with_context(|| format!("the original {} is missing", path.display()))?;
    let (types, ret) = types_json(&sig);
    match o.lang.as_str() {
        "python" => {
            let script = dir.join("original.py");
            std::fs::write(&script, harness::PYTHON)?;
            let py = if which("python3").is_some() {
                "python3"
            } else {
                "python"
            };
            Ok(Harness::new(
                py,
                vec![
                    script.display().to_string(),
                    types,
                    ret,
                    path.display().to_string(),
                    o.function.clone(),
                ],
            ))
        }
        "typescript" | "javascript" => {
            let script = dir.join("original.mjs");
            std::fs::write(&script, harness::NODE)?;
            let mut args = vec!["--no-warnings".to_string()];
            if path
                .extension()
                .is_some_and(|e| e == "ts" || e == "mts" || e == "cts")
            {
                args.push("--experimental-transform-types".into());
            }
            args.extend([
                script.display().to_string(),
                types,
                ret,
                path.display().to_string(),
                o.function.clone(),
            ]);
            Ok(Harness::new("node", args))
        }
        "rust" => {
            let bin = build_rust_original(
                &sig,
                &o.function,
                &path,
                &dir.join(format!("original-rs-{}", sig.name)),
                false,
            )?;
            Ok(Harness::new(bin.display().to_string(), vec![]))
        }
        "c" => {
            let bin = crate::native::build_c(
                &sig,
                &o.function,
                &path,
                &dir.join(format!("original-c-{}", sig.name)),
            )?;
            Ok(Harness::new(bin.display().to_string(), vec![]))
        }
        "go" => {
            let bin = crate::native::build_go(
                &sig,
                &o.function,
                &path,
                &dir.join(format!("original-go-{}", sig.name)),
                false,
            )?;
            let bin = std::fs::canonicalize(&bin).unwrap_or(bin);
            Ok(Harness::new(bin.display().to_string(), vec![]))
        }
        other => bail!(
            "no built-in harness for {other}: give the original as a command that speaks the wire format (`--original-cmd`)"
        ),
    }
}

/// A whole program as the original: `program-harness` runs it once for each case.
fn program_original(project: &Project, words: &[String], dir: &Path) -> Result<Harness> {
    let mut cmd = Vec::new();
    for w in words {
        match w.as_str() {
            "{original}" | "{binary}" => {
                let path = project
                    .original_path()
                    .context("the manifest names no original file")?;
                let path = std::fs::canonicalize(&path)
                    .with_context(|| format!("the original {} is missing", path.display()))?;
                if w == "{binary}" {
                    let dir = dir.join(format!("original-bin-{}", project.manifest.unit));
                    let bin = crate::program::build_rust(&path, &dir)?;
                    cmd.push(std::fs::canonicalize(&bin)?.display().to_string());
                } else {
                    cmd.push(path.display().to_string());
                }
            }
            _ => cmd.push(w.clone()),
        }
    }
    let mut h = program_harness(&cmd, crate::program::Shape::of(&project.sig()?))?;
    h.cwd = Some(project.dir.clone());
    Ok(h)
}

/// `rattle-anything program-harness -- CMD...`, which speaks the wire format for a program.
pub fn program_harness(cmd: &[String], shape: crate::program::Shape) -> Result<Harness> {
    let exe = std::env::current_exe().context("finding rattle-anything's own path")?;
    let mut args = vec!["program-harness".to_string()];
    if shape.bytes {
        args.push("--bytes".into());
    }
    if shape.errors {
        args.push("--errors".into());
    }
    if shape.files {
        args.push("--files".into());
    }
    args.push("--".into());
    args.extend(cmd.iter().cloned());
    let mut h = Harness::new(exe.display().to_string(), args);
    // A run may take up to program-harness's own limit, so allow a little more.
    h.case_timeout = std::time::Duration::from_secs(15);
    Ok(h)
}

/// The built shell of a program unit: the binary that reads stdin, calls the port and prints.
/// None for a `cmd:` runner, which only serves the function.
pub fn shell_binary(project: &Project, runner: &PortRunner) -> Result<Option<PathBuf>> {
    let name = project.manifest.unit.clone();
    match runner {
        PortRunner::Cmd(_) => Ok(None),
        PortRunner::Rattle => {
            let target = format!("//shell/{name}:{name}");
            let out = Command::new("bazel")
                .args(["build", &target])
                .current_dir(&project.dir)
                .output()
                .context("running bazel")?;
            if !out.status.success() {
                bail!(
                    "`bazel build {target}` failed:\n{}",
                    crate::runner::tail(&String::from_utf8_lossy(&out.stderr), 60)
                );
            }
            let bin = project.dir.join("bazel-bin/shell").join(&name).join(&name);
            Ok(Some(std::fs::canonicalize(&bin).unwrap_or(bin)))
        }
        PortRunner::Unproved => {
            let src = project.dir.join("shell").join(&name).join("src");
            let root = ["main.rt", "main.rs"]
                .iter()
                .map(|f| src.join(f))
                .find(|p| p.is_file())
                .with_context(|| {
                    format!("no shell/{name}/src: `rattle-anything bridge --refresh` writes it")
                })?;
            Ok(Some(build_unproved(project, &name, &root)?))
        }
        PortRunner::Preview => {
            build_preview(project, &project.dir, &project.all_sigs()?)?;
            let out_dir = project.state().join("preview");
            let bin = out_dir.join(format!("shell-{name}"));
            if !bin.exists() {
                let main = format!("shell-{name}.rs");
                std::fs::write(
                    out_dir.join(&main),
                    crate::shell::plain(&name, crate::program::Shape::of(&project.sig()?)),
                )?;
                let bin_name = format!("shell-{name}");
                rustc(
                    &out_dir,
                    &[
                        "--edition",
                        "2021",
                        "-O",
                        "-A",
                        "warnings",
                        "-C",
                        "overflow-checks=on",
                        &main,
                        "--extern",
                        "port=libport.rlib",
                        "-o",
                        &bin_name,
                    ],
                )?;
            }
            Ok(Some(std::fs::canonicalize(&bin)?))
        }
    }
}

/// Compiles a Rust original with the same harness that the Rattle port uses. With `watch`, it notes which
/// blocks each case went through.
fn build_rust_original(
    sig: &Signature,
    function: &str,
    path: &Path,
    dir: &Path,
    watch: bool,
) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let src = std::fs::read_to_string(path)?;
    let callee = function.replace('.', "::");
    // Inner attributes such as `#![no_std]` belong to a crate, not a module.
    let mut module = without_inner_attributes(&src);
    // The harness is a child module of the original's, so it can reach private functions,
    // methods and fields as they are.
    let mut harness = match crate::objects::rust_shim(sig, function, &src) {
        Some(shim) => harness::rust_calling(sig, crate::objects::CALLEE, "shim", &shim),
        None => harness::rust_calling(sig, &callee, "super", ""),
    }
    .replacen("\nfn main() {", "\npub fn main() {", 1);
    if watch {
        harness = with_went(harness);
    }
    module.push_str(
        "\n\n#[allow(dead_code, unused_imports, clippy::all)]\npub mod rattle_anything_harness {\n",
    );
    module.push_str(&harness);
    module.push_str("}\n");
    let main = "mod original;\n\nfn main() {\n    original::rattle_anything_harness::main();\n}\n";
    let bin = dir.join("original-bin");
    let stamp = crate::gate::hash(&format!("{module}\n{main}"));
    if bin.exists() && std::fs::read_to_string(dir.join("stamp")).is_ok_and(|s| s == stamp) {
        return Ok(bin);
    }
    std::fs::write(dir.join("original.rs"), module)?;
    std::fs::write(dir.join("main.rs"), main)?;
    let mut args = vec![
        "--edition",
        "2021",
        "-A",
        "warnings",
        "-C",
        "overflow-checks=on",
        "main.rs",
        "-o",
        "original-bin",
    ];
    if watch {
        // Not optimized, so that each line stays where it is.
        args.extend(["-C", "debug-assertions=off"]);
        args.extend(RUST_COVER);
    } else {
        args.push("-O");
    }
    let alone = rustc(dir, &args);
    let Err(alone) = alone else {
        std::fs::write(dir.join("stamp"), stamp)?;
        return Ok(bin);
    };
    // It needs its crate: other modules, features or dependencies.
    match crate::package::build_rust_in_crate(path, &harness, dir, watch)
        .context("compiling the Rust original in a copy of its crate")?
    {
        Some(bin) => Ok(bin),
        None => Err(alone).context(
            "compiling the Rust original with its harness. No Cargo.toml covers it, so it must build alone with std: add one, or record it with --original-cmd",
        ),
    }
}

fn rustc(dir: &Path, args: &[&str]) -> Result<()> {
    let out = Command::new("rustc")
        .args(args)
        .current_dir(dir)
        .output()
        .context("running rustc. Is Rust installed?")?;
    if !out.status.success() {
        bail!(
            "rustc failed:\n{}",
            crate::runner::tail(&String::from_utf8_lossy(&out.stderr), 60)
        );
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq)]
pub enum PortRunner {
    /// Rattle's own build, through Bazel: what the gate trusts.
    Rattle,
    /// Contracts stripped and compiled with rustc. Behavior only.
    Preview,
    /// Rattle's compiler step by step, linked with `--unproved`, without Bazel: Rattle's
    /// dialect and semantics, but no proofs.
    Unproved,
    Cmd(Vec<String>),
}

impl PortRunner {
    pub fn parse(s: &str, project: &Project) -> Result<PortRunner> {
        Ok(match s {
            "rattle" => PortRunner::Rattle,
            "preview" => PortRunner::Preview,
            "unproved" => PortRunner::Unproved,
            "auto" => {
                if rattle_available(project) {
                    PortRunner::Rattle
                } else {
                    PortRunner::Preview
                }
            }
            other => {
                if let Some(cmd) = other.strip_prefix("cmd:") {
                    PortRunner::Cmd(cmd.split_whitespace().map(String::from).collect())
                } else {
                    bail!(
                        "unknown runner `{other}`: use auto, rattle, unproved, preview or cmd:<command>"
                    )
                }
            }
        })
    }

    pub fn label(&self) -> String {
        match self {
            PortRunner::Rattle => "rattle".into(),
            PortRunner::Preview => "preview (rustc, contracts stripped)".into(),
            PortRunner::Unproved => "unproved (Rattle's compiler, no proofs)".into(),
            PortRunner::Cmd(c) => format!("cmd: {}", c.join(" ")),
        }
    }
}

/// Whether Rattle's toolchain can build this crate: Bazel is installed and the Rattle folder
/// that MODULE.bazel points at has a bootstrapped compiler.
pub fn rattle_available(project: &Project) -> bool {
    which("bazel").is_some() && compiler_path(project).is_some()
}

pub fn compiler_path(project: &Project) -> Option<PathBuf> {
    let home = project.rattle_home()?;
    let p = home.join("rattle/build/rattle");
    p.is_file().then_some(p)
}

/// The Bazel workspace that holds `dir`, and `dir` as a package in it. A project is its own
/// workspace; the copy that `mutate` works in is a package inside the project's.
fn workspace(dir: &Path) -> (PathBuf, String) {
    for a in dir.ancestors() {
        if a.join("MODULE.bazel").is_file() {
            let package = dir.strip_prefix(a).unwrap_or(Path::new(""));
            let root = if a.as_os_str().is_empty() {
                Path::new(".")
            } else {
                a
            };
            return (root.to_path_buf(), package.display().to_string());
        }
    }
    (dir.to_path_buf(), String::new())
}

/// The label of the port that `dir` holds.
pub fn port_label(dir: &Path) -> String {
    format!("//{}:port", workspace(dir).1)
}

/// Runs `bazel build` on a label of `dir`'s workspace: whether it succeeded, and its log.
pub fn bazel_build(dir: &Path, label: &str) -> Result<(bool, String)> {
    bazel(dir, "build", label)
}

pub fn bazel(dir: &Path, verb: &str, label: &str) -> Result<(bool, String)> {
    // `.bazelrc` puts the proved library there. Bazel's own output is kept for the report, so the wait has no other sign.
    if cache_dir().is_some_and(|c| !c.join("bazel").exists()) {
        eprintln!(
            "This first build also proves Rattle's standard library: once per compiler, it takes minutes."
        );
    }
    let out = Command::new("bazel")
        .args([verb, label])
        .current_dir(workspace(dir).0)
        .output()
        .context("running bazel")?;
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    Ok((out.status.success(), log))
}

pub fn needs_bazel() -> Result<()> {
    if which("bazel").is_none() {
        bail!(
            "bazel isn't installed: Rattle builds through Bazel (Bazelisk as `bazel`). Use --runner preview for a behavior-only check"
        );
    }
    Ok(())
}

/// Whether a failed build's log has an error about a place in the source: `error: ..` and then
/// `--> FILE:LINE`, from Rattle or rustc. A full disk or a killed compiler leaves none, and says
/// nothing about the code.
pub fn blames_the_source(log: &str) -> bool {
    let mut near = 0;
    for l in log.lines() {
        if l.starts_with("error") {
            near = 5;
        } else if near > 0 {
            if l.trim_start().starts_with("--> ") {
                return true;
            }
            near -= 1;
        }
    }
    false
}

pub fn port(project: &Project, runner: &PortRunner) -> Result<Harness> {
    let mut h = port_harness(project, runner)?;
    h.prelude = project.unit_line();
    Ok(h)
}

fn port_harness(project: &Project, runner: &PortRunner) -> Result<Harness> {
    match runner {
        PortRunner::Cmd(cmd) => {
            let (program, args) = cmd.split_first().context("empty port command")?;
            let mut h = Harness::new(program.clone(), args.to_vec());
            h.cwd = Some(project.dir.clone());
            Ok(h)
        }
        PortRunner::Rattle => {
            needs_bazel()?;
            let (root, package) = workspace(&project.dir);
            let package = Path::new(&package).join("harness");
            let label = format!("//{}:harness", package.display());
            let (ok, log) = bazel_build(&project.dir, &label)?;
            if !ok {
                bail!(
                    "`bazel build {label}` failed:\n{}",
                    crate::runner::tail(&log, 60)
                );
            }
            let bin = root.join("bazel-bin").join(package).join("harness");
            Ok(Harness::new(bin.display().to_string(), vec![]))
        }
        PortRunner::Preview => {
            let bin = build_preview(project, &project.dir, &project.all_sigs()?)?;
            Ok(Harness::new(bin.display().to_string(), vec![]))
        }
        PortRunner::Unproved => {
            let main = project.dir.join("harness/src/main.rs");
            let bin = build_unproved(project, "harness", &main)?;
            Ok(Harness::new(bin.display().to_string(), vec![]))
        }
    }
}

/// The standard library's crates, in order, each with the crates it depends on.
pub const LIBRARY: [(&str, &[&str]); 7] = [
    ("core", &[]),
    ("os", &["core"]),
    ("access", &["core", "os"]),
    ("heap", &["core", "access", "os"]),
    ("global", &["core"]),
    ("alloc", &["core", "global"]),
    ("std", &["core", "access", "alloc", "global", "heap", "os"]),
];

/// Rattle's compiler: `RATTLE_COMPILER`, the bootstrapped one in the Rattle folder, or
/// `rattle` on the PATH. A bootstrap still on its later stages already has its stage-1
/// compiler, which has every step the unproved runner uses.
pub fn rattle_compiler(project: &Project) -> Option<PathBuf> {
    std::env::var_os("RATTLE_COMPILER")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| compiler_path(project))
        .or_else(|| which("rattle"))
        .or_else(|| {
            let p = project.rattle_home()?.join("rattle/build/stage1/bootstrap");
            p.is_file().then_some(p)
        })
}

/// Builds the binary crate `name` at `root` against the port with Rattle's compiler, one step at
/// a time as Rattle's own bootstrap does: `interface`, `codegen-interface` and `object --baseline`
/// for each crate, then `link --unproved`. So the bootstrap compiler, which has only these steps,
/// works as well as `rattle`. No proof is checked. The standard library is compiled from the
/// Rattle folder's sources once, into `.rattle-anything/unproved/library`.
pub fn build_unproved(project: &Project, name: &str, root: &Path) -> Result<PathBuf> {
    let compiler = rattle_compiler(project).context(
        "no Rattle compiler: run `rattle-anything toolchain install`, or bootstrap Rattle (its README) and set RATTLE_HOME to the folder that holds rattle/, or RATTLE_COMPILER to the compiler",
    )?;
    let library = project
        .rattle_home()
        .map(|h| h.join("rattle/library"))
        .filter(|l| l.join("core/src/lib.rt").is_file())
        .context(
            "Rattle's compiler builds the standard library from Rattle's sources: set RATTLE_HOME to the folder that holds rattle/",
        )?;
    let src = project.dir.join("src");
    let port_root = ["lib.rt", "lib.rs"]
        .iter()
        .map(|f| src.join(f))
        .find(|p| p.is_file())
        .context("no src/lib.rt or src/lib.rs to build")?;
    let out_dir = project.state().join("unproved");
    std::fs::create_dir_all(&out_dir)?;
    let compiler_id = {
        let meta = std::fs::metadata(&compiler).ok();
        format!(
            "{}\n{:?}\n{:?}\n{}\n",
            compiler.display(),
            meta.as_ref().map(|m| m.len()),
            meta.and_then(|m| m.modified().ok()),
            library.display()
        )
    };
    let fresh = |dir: &Path, stamp_name: &str, stamp: &str| {
        std::fs::read_to_string(dir.join(stamp_name)).is_ok_and(|s| s == stamp)
    };

    // The standard library, once per compiler, for every project.
    let lib_stamp = crate::gate::hash(&compiler_id);
    let lib_dir = library_cache(project).join(&lib_stamp[..16]);
    if !fresh(&lib_dir, "library.stamp", &lib_stamp) {
        eprintln!(
            "Compiling Rattle's standard library into {}: once per compiler, it takes minutes.",
            lib_dir.display()
        );
        // Built aside and moved into place, so a build that stops halfway, or one beside it,
        // leaves no half-built library.
        let parent = lib_dir.parent().context("library cache")?;
        std::fs::create_dir_all(parent)?;
        let staging = parent.join(format!("{}.{}", &lib_stamp[..16], std::process::id()));
        let _ = std::fs::remove_dir_all(&staging);
        std::fs::create_dir_all(&staging)?;
        for (crate_name, deps) in LIBRARY {
            let deps: Vec<(&Path, &str)> = deps.iter().map(|d| (staging.as_path(), *d)).collect();
            compile_crate(
                &compiler,
                crate_name,
                &library.join(crate_name).join("src/lib.rt"),
                &staging,
                &deps,
            )?;
        }
        std::fs::write(staging.join("library.stamp"), &lib_stamp)?;
        let _ = std::fs::remove_dir_all(&lib_dir);
        if std::fs::rename(&staging, &lib_dir).is_err() {
            // Another build put it there first.
            let _ = std::fs::remove_dir_all(&staging);
        }
    }

    // The port, again whenever its sources change.
    let mut port_fingerprint = compiler_id.clone();
    for f in crate::lint::files_under(&src) {
        port_fingerprint.push_str(&f.display().to_string());
        port_fingerprint.push_str(&std::fs::read_to_string(&f).unwrap_or_default());
    }
    let port_stamp = crate::gate::hash(&port_fingerprint);
    let std_deps = [(lib_dir.as_path(), "core"), (lib_dir.as_path(), "std")];
    if !fresh(&out_dir, "port.stamp", &port_stamp) {
        let _ = std::fs::remove_file(out_dir.join("port.stamp"));
        compile_crate(&compiler, "port", &port_root, &out_dir, &std_deps)?;
        std::fs::write(out_dir.join("port.stamp"), &port_stamp)?;
    }

    // The binary, linked with everything below it.
    let bin = out_dir.join(name);
    let stamp = crate::gate::hash(&format!(
        "{port_stamp}\n{}\n{}",
        root.display(),
        std::fs::read_to_string(root).unwrap_or_default()
    ));
    let stamp_file = out_dir.join(format!("{name}.stamp"));
    if bin.exists() && fresh(&out_dir, &format!("{name}.stamp"), &stamp) {
        return Ok(bin);
    }
    let _ = std::fs::remove_file(&stamp_file);
    let mut deps = std_deps.to_vec();
    deps.push((out_dir.as_path(), "port"));
    let crate_name = name.replace('-', "_");
    compile_crate(&compiler, &crate_name, root, &out_dir, &deps)?;
    let link = out_dir.join(format!("{crate_name}.link"));
    let _ = std::fs::remove_file(&link);
    let mut cmd = Command::new(&compiler);
    cmd.args(["link", "--unproved", "--library-crates", &library_names()])
        .args(["--crate-name", &crate_name, "--output"])
        .arg(&link);
    for (c, _) in LIBRARY {
        cmd.arg(lib_dir.join(format!("{c}.object")));
    }
    cmd.arg(out_dir.join("port.object"));
    cmd.arg(out_dir.join(format!("{crate_name}.object")));
    run_step(cmd, "link", &crate_name)?;
    std::fs::rename(&link, &bin)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755))?;
    }
    std::fs::write(&stamp_file, stamp)?;
    Ok(bin)
}

/// The folder for what every project shares: `RATTLE_ANYTHING_CACHE`, else `rattle-anything`
/// in the user's cache folder.
pub fn cache_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("RATTLE_ANYTHING_CACHE") {
        return Some(PathBuf::from(dir));
    }
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .map(|b| b.join("rattle-anything"))
}

/// Where compiled standard libraries are kept: the shared cache, else the project's own state
/// folder.
fn library_cache(project: &Project) -> PathBuf {
    match cache_dir() {
        Some(c) => c.join("library"),
        None => project.state().join("unproved/library"),
    }
}

pub fn library_names() -> String {
    let names: Vec<&str> = LIBRARY.iter().map(|(n, _)| *n).collect();
    names.join(",")
}

/// Runs the three compile steps of one crate into `out_dir`, side by side, as Rattle's
/// bootstrap does. `deps` are the crates it uses, each in the folder that holds its files.
fn compile_crate(
    compiler: &Path,
    crate_name: &str,
    root: &Path,
    out_dir: &Path,
    deps: &[(&Path, &str)],
) -> Result<()> {
    let steps: [&[&str]; 3] = [
        &["interface"],
        &["codegen-interface"],
        &["object", "--baseline"],
    ];
    std::thread::scope(|scope| {
        let jobs: Vec<_> = steps
            .iter()
            .map(|step| {
                scope.spawn(move || {
                    let mut cmd = Command::new(compiler);
                    cmd.arg(step[0])
                        .args(["--library-crates", &library_names()])
                        .args(["--crate-name", crate_name, "--output"])
                        .arg(out_dir.join(format!("{crate_name}.{}", step[0])));
                    for (dir, dep) in deps {
                        cmd.arg("--interface")
                            .arg(dir.join(format!("{dep}.interface")))
                            .arg("--codegen-interface")
                            .arg(dir.join(format!("{dep}.codegen-interface")));
                    }
                    cmd.args(&step[1..]).arg(root);
                    run_step(cmd, step[0], crate_name)
                })
            })
            .collect();
        // The first failing step's message, so an error in the source is said once.
        let mut first = Ok(());
        for job in jobs {
            let result = job
                .join()
                .unwrap_or_else(|_| bail!("a compile step panicked"));
            if first.is_ok() {
                first = result;
            }
        }
        first
    })
}

fn run_step(mut cmd: Command, step: &str, crate_name: &str) -> Result<()> {
    let out = cmd.output().context("running Rattle's compiler")?;
    if !out.status.success() {
        bail!(
            "Rattle's compiler failed on `{step}` of the crate `{crate_name}`:\n{}",
            crate::runner::tail(
                &format!(
                    "{}{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                ),
                60
            )
        );
    }
    Ok(())
}

/// The harness's `main`, saying which blocks each case went through.
fn with_went(mut harness: String) -> String {
    for (at, more) in [
        ("fn main() {\n", "    went::begin();\n"),
        (
            "        let id = read_u64(&mut p);\n",
            "        went::start(id);\n",
        ),
        (
            "        println!(\"{}\", out);\n",
            "        went::tell();\n",
        ),
    ] {
        harness = harness.replacen(at, &format!("{at}{more}"), 1);
    }
    harness.push_str(RUST_WENT);
    harness
}

/// Strips the crate's sources into `.rattle-anything/preview` and compiles them with rustc.
/// A build of the same stripped sources and harness is reused.
pub fn build_preview(project: &Project, crate_dir: &Path, sigs: &[Signature]) -> Result<PathBuf> {
    build_preview_as(project, crate_dir, sigs, false)
}

/// The port as rustc builds it, which notes the port's lines that each case ran.
pub fn port_watched(project: &Project) -> Result<Watched> {
    let bin = build_preview_as(project, &project.dir, &project.all_sigs()?, true)?;
    let bin = std::fs::canonicalize(bin)?;
    let src = std::fs::canonicalize(project.state().join("preview-watched/src"))?;
    let starts = block_starts(&bin)?;
    // Each file has its own lines, so only a port in one file gets a report of them.
    let mut map = Map::Told;
    for f in crate::lint::files_under(&src) {
        let Some((Map::Blocks(more), _)) =
            reach::blocks(&bin, "rattle_anything_base", &f, Some(&starts))
        else {
            continue;
        };
        if let Map::Blocks(all) = &mut map {
            for (id, b) in more {
                if !b.lines.is_empty() {
                    all.insert(id, b);
                }
            }
        } else {
            map = Map::Blocks(more);
        }
    }
    let mut harness = Harness::new(bin.display().to_string(), vec![]);
    harness.prelude = project.unit_line();
    Ok(Watched {
        harness,
        blind: String::new(),
        map,
        places: Places::new(),
    })
}

/// Where a watched build's blocks start, as it says itself.
fn block_starts(bin: &Path) -> Result<Vec<u64>> {
    let out = Command::new(bin)
        .env("RATTLE_ANYTHING_BLOCKS", "1")
        .output()?;
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| u64::from_str_radix(l, 16).ok())
        .collect())
}

fn build_preview_as(
    project: &Project,
    crate_dir: &Path,
    sigs: &[Signature],
    watch: bool,
) -> Result<PathBuf> {
    let name = if watch { "preview-watched" } else { "preview" };
    let out_dir = project.state().join(name);
    let staged = project.state().join(format!("{name}-src"));
    let how: Vec<&str> = if watch {
        [&["-C", "debug-assertions=off"], RUST_COVER].concat()
    } else {
        vec!["-O"]
    };
    let _ = std::fs::remove_dir_all(&staged);
    std::fs::create_dir_all(&staged)?;
    copy_stripped(&crate_dir.join("src"), &staged)?;
    if !staged.join("lib.rs").exists() {
        bail!("no src/lib.rt or src/lib.rs to preview");
    }
    let mut main = harness::rust_units(sigs, "port", "");
    if watch {
        main = with_went(main);
    }
    let mut fingerprint = main.clone();
    for f in crate::lint::files_under(&staged) {
        fingerprint.push_str(&f.display().to_string());
        fingerprint.push_str(&std::fs::read_to_string(&f).unwrap_or_default());
    }
    let stamp = crate::gate::hash(&fingerprint);
    let bin = out_dir.join("harness");
    if bin.exists() && std::fs::read_to_string(out_dir.join("stamp")).is_ok_and(|s| s == stamp) {
        let _ = std::fs::remove_dir_all(&staged);
        return Ok(bin);
    }
    let _ = std::fs::remove_dir_all(&out_dir);
    std::fs::create_dir_all(&out_dir)?;
    std::fs::rename(&staged, out_dir.join("src"))?;
    let build = |more: &[&str]| {
        let same = [
            "--edition",
            "2021",
            "-A",
            "warnings",
            "-C",
            "overflow-checks=on",
        ];
        rustc(&out_dir, &[&same, how.as_slice(), more].concat())
    };
    build(&[
        "--crate-type",
        "rlib",
        "--crate-name",
        "port",
        "src/lib.rs",
        "-o",
        "libport.rlib",
    ])
    .context(
        "the preview couldn't compile the port. Rattle-only code that the preview can't strip \
         (a Model's view in code, std::slot, &pin) needs --runner rattle",
    )?;
    std::fs::write(out_dir.join("main.rs"), main)?;
    build(&["main.rs", "--extern", "port=libport.rlib", "-o", "harness"])?;
    std::fs::write(out_dir.join("stamp"), stamp)?;
    Ok(bin)
}

fn copy_stripped(from: &Path, to: &Path) -> Result<()> {
    for entry in std::fs::read_dir(from).with_context(|| format!("reading {}", from.display()))? {
        let entry = entry?;
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            std::fs::create_dir_all(to.join(&name))?;
            copy_stripped(&p, &to.join(&name))?;
            continue;
        }
        let text = std::fs::read_to_string(&p)?;
        let (stem_name, rattle_syntax) = if let Some(stem) = name.strip_suffix(".rt") {
            let dialect_rust = source::inner_attrs(&text)
                .iter()
                .any(|a| a.contains("dialect(Rust)"));
            (format!("{stem}.rs"), !dialect_rust)
        } else if name.ends_with(".rs") {
            (name.clone(), false)
        } else {
            continue;
        };
        std::fs::write(to.join(stem_name), strip::strip(&text, rattle_syntax))?;
    }
    Ok(())
}

/// Rust source without its inner attributes (`#![..]`, over several lines too), each replaced
/// by blank lines so that line numbers stay as they were.
fn without_inner_attributes(src: &str) -> String {
    let code = crate::source::mask(src);
    let mut out = String::with_capacity(src.len());
    let mut from = 0;
    while let Some(off) = code[from..].find("#![") {
        let at = from + off;
        let Some(end) = crate::source::matching(&code, at + 2) else {
            break;
        };
        out.push_str(&src[from..at]);
        out.push_str(&"\n".repeat(src[at..=end].matches('\n').count()));
        from = end + 1;
    }
    out.push_str(&src[from..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_inner_attributes() {
        let src = "//! Doc.\n#![forbid(unsafe_code)]\n#![allow(\n    // why\n    clippy::x,\n)]\nfn f() {}\n";
        let out = without_inner_attributes(src);
        assert!(!out.contains("#!["), "{out}");
        assert!(!out.contains("clippy::x"), "{out}");
        // Line numbers stay as they were.
        assert_eq!(out.lines().count(), src.lines().count());
        assert!(out.contains("fn f() {}"));
    }
}
