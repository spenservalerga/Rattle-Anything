//! Originals that are part of a package: a file of a Go package or a Rust crate that needs its
//! siblings, its package's other modules or its dependencies. They build where the package is,
//! or from a copy, and nothing is written to the user's files.

use crate::native::run_compiler;
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The closest folder at or above `dir` that holds a file called `name`.
fn above(dir: &Path, name: &str) -> Option<PathBuf> {
    dir.ancestors()
        .find(|d| d.join(name).is_file())
        .map(Path::to_path_buf)
}

fn write_if_changed(path: &Path, text: &[u8]) -> Result<()> {
    if std::fs::read(path).is_ok_and(|old| old == text) {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, text).with_context(|| format!("writing {}", path.display()))
}

// ---------------------------------------------------------------------------------------------
// Go

/// The name in a Go file's `package` clause.
fn go_package(source: &str) -> Option<&str> {
    source.lines().find_map(|l| {
        let rest = l.strip_prefix("package ")?;
        rest.split(|c: char| !(c == '_' || c.is_alphanumeric()))
            .next()
    })
}

/// The other files of a Go file's package, tests left out. Go picks among them by platform.
pub fn go_siblings(path: &Path, source: &str) -> Vec<(PathBuf, String)> {
    let Some(package) = go_package(source) else {
        return vec![];
    };
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.ends_with(".go")
            || name.ends_with("_test.go")
            || path.file_name() == p.file_name()
            || name.starts_with(['_', '.'])
        {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(&p) {
            if go_package(&text) == Some(package) {
                out.push((p, text));
            }
        }
    }
    out.sort();
    out
}

/// A Go file as part of the harness's package: `func main` makes room for the harness's, and
/// with `package_main` the package is renamed.
pub fn go_file(source: &str, package_main: bool) -> String {
    let mut out = String::with_capacity(source.len() + 32);
    let mut renamed = !package_main;
    for line in source.lines() {
        if !renamed && line.starts_with("package ") {
            // One line for one line, so that errors name the original's lines.
            out.push_str("package main");
            renamed = true;
        } else if line.starts_with("func main()") {
            out.push_str(&line.replacen("main()", "rattleAnythingOriginalMain()", 1));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

/// Builds `harness` (Go code of package main) in the package of the original at `path`, which
/// a `go.mod` covers. The harness's files are an overlay: Go sees them in the package's folder,
/// and the folder itself doesn't change. None if there's no `go.mod`.
pub fn build_go_in_module(
    path: &Path,
    harness: &str,
    dir: &Path,
    watch: bool,
) -> Result<Option<PathBuf>> {
    let path = std::fs::canonicalize(path)?;
    let package_dir = path.parent().context("the original has no folder")?;
    let Some(root) = above(package_dir, "go.mod") else {
        return Ok(None);
    };
    let source = std::fs::read_to_string(&path)?;
    let package = go_package(&source).context("no `package` clause in the Go source")?;
    let dir = std::fs::canonicalize(dir)?;
    let mut overlay = serde_json::Map::new();
    let mut files = go_siblings(&path, &source);
    files.push((path.clone(), source.clone()));
    // Each file of the package that a rewritten copy takes the place of.
    let mut copies = Vec::new();
    let mut add = |at: PathBuf, name: &str, text: &str| -> Result<()> {
        let real = dir.join("overlay").join(name);
        write_if_changed(&real, text.as_bytes())?;
        overlay.insert(
            at.display().to_string(),
            Value::String(real.display().to_string()),
        );
        Ok(())
    };
    let target = if package == "main" {
        for (k, (p, text)) in files.iter().enumerate() {
            if watch || text.lines().any(|l| l.starts_with("func main()")) {
                let name = format!("original{k}.go");
                add(p.clone(), &name, &go_file(text, false))?;
                copies.push((p.clone(), dir.join("overlay").join(name)));
            }
        }
        add(
            package_dir.join("rattle_anything_harness.go"),
            "harness.go",
            harness,
        )?;
        ".".to_string()
    } else {
        let module = std::fs::read_to_string(root.join("go.mod"))?;
        let module = module
            .lines()
            .find_map(|l| l.trim().strip_prefix("module "))
            .map(|m| m.split("//").next().unwrap_or(m).trim().trim_matches('"'))
            .context("go.mod names no module")?;
        let mut import = if module == "std" {
            String::new()
        } else {
            module.to_string()
        };
        for part in package_dir.strip_prefix(&root)?.components() {
            if !import.is_empty() {
                import.push('/');
            }
            import.push_str(&part.as_os_str().to_string_lossy());
        }
        if watch {
            for (k, (p, text)) in files.iter().enumerate() {
                let name = format!("original{k}.go");
                add(p.clone(), &name, text)?;
                copies.push((p.clone(), dir.join("overlay").join(name)));
            }
        }
        let in_package = harness
            .replacen("package main", &format!("package {package}"), 1)
            .replacen("func main()", "func RattleAnythingHarness()", 1);
        add(
            package_dir.join("rattle_anything_harness.go"),
            "harness.go",
            &in_package,
        )?;
        // Below the package's own folder, so that it may import an `internal` package.
        add(
            package_dir.join("rattle_anything_main/main.go"),
            "main.go",
            &format!(
                "package main\n\nimport original \"{import}\"\n\nfunc main() {{\n\toriginal.RattleAnythingHarness()\n}}\n"
            ),
        )?;
        "./rattle_anything_main".to_string()
    };
    if watch {
        crate::native::rewrite_go(&path, &copies, &dir)?;
    }
    let list = dir.join("overlay.json");
    write_if_changed(
        &list,
        serde_json::json!({ "Replace": overlay })
            .to_string()
            .as_bytes(),
    )?;
    let bin = dir.join("harness-in-module");
    // Always runs: Go's own cache knows whether any file of the package changed.
    run_compiler(
        Command::new("go")
            .args(["build", "-overlay"])
            .arg(&list)
            .arg("-o")
            .arg(&bin)
            .arg(&target)
            .current_dir(package_dir),
        "go build",
    )?;
    Ok(Some(bin))
}

// ---------------------------------------------------------------------------------------------
// Rust

/// The file that `path` belongs to a crate through: what `cargo metadata` says of the package.
fn cargo_package(manifest: &Path) -> Result<(Value, PathBuf)> {
    let out = Command::new("cargo")
        .args([
            "metadata",
            "--no-deps",
            "--format-version",
            "1",
            "--manifest-path",
        ])
        .arg(manifest)
        .output()
        .context("running cargo. Is Rust installed?")?;
    if !out.status.success() {
        bail!(
            "cargo can't read {}:\n{}",
            manifest.display(),
            crate::runner::tail(&String::from_utf8_lossy(&out.stderr), 20)
        );
    }
    let all: Value = serde_json::from_slice(&out.stdout)?;
    let root = PathBuf::from(all["workspace_root"].as_str().unwrap_or("."));
    let package = all["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| {
            p["manifest_path"]
                .as_str()
                .and_then(|m| std::fs::canonicalize(m).ok())
                == std::fs::canonicalize(manifest).ok()
        })
        .with_context(|| format!("{} is a workspace without a package", manifest.display()))?;
    Ok((package.clone(), root))
}

/// The files of a package, relative to its folder: not build output, hidden files, packages
/// inside it or ports of it.
fn package_files(dir: &Path, skip: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, root: &Path, skip: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                if name == "target"
                    || name == "node_modules"
                    || skip.starts_with(&p)
                    || p.join("Cargo.toml").is_file()
                    || p.join("rattle-anything.json").is_file()
                {
                    continue;
                }
                walk(&p, root, skip, out);
            } else if p.is_file() {
                if let Ok(r) = p.strip_prefix(root) {
                    out.push(r.to_path_buf());
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, skip, &mut out);
    out
}

fn quoted(s: &str) -> String {
    Value::String(s.to_string()).to_string()
}

fn string_list(v: &Value) -> String {
    let items: Vec<String> = v
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str())
        .map(quoted)
        .collect();
    format!("[{}]", items.join(", "))
}

/// A manifest for the copy of `package`, written out from what cargo resolved, so that nothing
/// is inherited from a workspace that the copy isn't in.
fn manifest(package: &Value, root: &str, build_script: Option<&str>) -> Result<String> {
    let text = |v: &Value| v.as_str().unwrap_or("").to_string();
    let mut s = String::from("# Generated by rattle-anything.\n[workspace]\n\n[package]\n");
    let _ = writeln!(s, "name = {}", quoted(&text(&package["name"])));
    let _ = writeln!(s, "version = {}", quoted(&text(&package["version"])));
    let _ = writeln!(s, "edition = {}", quoted(&text(&package["edition"])));
    if let Some(links) = package["links"].as_str() {
        let _ = writeln!(s, "links = {}", quoted(links));
    }
    match build_script {
        Some(b) => {
            let _ = writeln!(s, "build = {}", quoted(b));
        }
        None => s.push_str("build = false\n"),
    }
    s.push_str("autobins = false\nautotests = false\nautoexamples = false\nautobenches = false\n");
    let _ = writeln!(
        s,
        "\n[lib]\nname = \"rattle_anything_crate\"\npath = {}\n\n[[bin]]\nname = \"rattle-anything-original\"\npath = \"rattle_anything_main.rs\"\n",
        quoted(root)
    );
    s.push_str("[profile.release]\noverflow-checks = true\n\n[features]\n");
    for (name, on) in package["features"].as_object().into_iter().flatten() {
        let _ = writeln!(s, "{} = {}", quoted(name), string_list(on));
    }
    for d in package["dependencies"].as_array().into_iter().flatten() {
        let table = match d["kind"].as_str() {
            Some("dev") => continue,
            Some("build") => "build-dependencies",
            _ => "dependencies",
        };
        let name = text(&d["name"]);
        let key = d["rename"].as_str().unwrap_or(&name);
        let target = match d["target"].as_str() {
            Some(t) => format!("target.{}.", quoted(t)),
            None => String::new(),
        };
        let _ = writeln!(s, "\n[{target}{table}.{}]", quoted(key));
        if key != name {
            let _ = writeln!(s, "package = {}", quoted(&name));
        }
        if let Some(p) = d["path"].as_str() {
            let _ = writeln!(s, "path = {}", quoted(p));
        } else {
            let _ = writeln!(s, "version = {}", quoted(&text(&d["req"])));
            if let Some(git) = d["source"].as_str().and_then(|x| x.strip_prefix("git+")) {
                let git = git.split('#').next().unwrap_or(git);
                let (url, query) = git.split_once('?').unwrap_or((git, ""));
                let _ = writeln!(s, "git = {}", quoted(url));
                if let Some((k, v)) = query.split_once('=') {
                    let _ = writeln!(s, "{k} = {}", quoted(v));
                }
            }
        }
        if d["uses_default_features"].as_bool() == Some(false) {
            s.push_str("default-features = false\n");
        }
        if d["optional"].as_bool() == Some(true) {
            s.push_str("optional = true\n");
        }
        let _ = writeln!(s, "features = {}", string_list(&d["features"]));
    }
    Ok(s)
}

/// A crate root without `#![no_std]`: the harness, inside the crate, needs `std`.
fn with_std(source: &str) -> String {
    source
        .lines()
        .map(|l| {
            if l.trim_start().starts_with("#![") && l.contains("no_std") && l.contains(']') {
                "\n".to_string()
            } else {
                format!("{l}\n")
            }
        })
        .collect()
}

/// Builds a copy of the crate that the original at `path` belongs to, with `harness` (Rust code
/// whose entry is `pub fn main`) as a child module of the original's. None if no `Cargo.toml`
/// covers the file. With `watch`, it counts which of its blocks run.
pub fn build_rust_in_crate(
    path: &Path,
    harness: &str,
    dir: &Path,
    watch: bool,
) -> Result<Option<PathBuf>> {
    let path = std::fs::canonicalize(path)?;
    let Some(package_dir) = path.parent().and_then(|d| above(d, "Cargo.toml")) else {
        return Ok(None);
    };
    let (package, workspace) = cargo_package(&package_dir.join("Cargo.toml"))?;
    let targets: Vec<(Vec<String>, PathBuf)> = package["targets"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|t| {
            let kinds = t["kind"].as_array().into_iter().flatten();
            let src = t["src_path"].as_str().unwrap_or("");
            (
                kinds.filter_map(|k| k.as_str()).map(String::from).collect(),
                std::fs::canonicalize(src).unwrap_or_else(|_| PathBuf::from(src)),
            )
        })
        .collect();
    let with_kind = |k: &str| {
        targets
            .iter()
            .find(|(kinds, _)| kinds.iter().any(|x| x == k))
            .map(|(_, p)| p.clone())
    };
    if with_kind("proc-macro").is_some() {
        bail!(
            "the original is in a procedural macro crate, which only a compiler can call: copy the function into a file of its own"
        );
    }
    // A target's own file is its root; any other file is taken for a module of the library.
    let root = targets
        .iter()
        .find(|(kinds, p)| *p == path && !kinds.iter().any(|k| k == "custom-build"))
        .map(|(_, p)| p.clone())
        .or_else(|| {
            ["lib", "rlib", "cdylib", "staticlib", "dylib", "bin"]
                .iter()
                .find_map(|k| with_kind(k))
        })
        .context("the original's package has no library or program")?;
    let inside = |p: &Path| -> Result<PathBuf> {
        Ok(p.strip_prefix(&package_dir)
            .with_context(|| format!("{} is outside its package's folder", p.display()))?
            .to_path_buf())
    };
    let (root, original) = (inside(&root)?, inside(&path)?);
    let build_script = match with_kind("custom-build") {
        Some(p) => Some(inside(&p)?.display().to_string()),
        None => None,
    };

    std::fs::create_dir_all(dir)?;
    let dir = std::fs::canonicalize(dir)?;
    let copy = dir.join("crate");
    let mut kept: BTreeSet<PathBuf> = ["Cargo.toml", "Cargo.lock", "rattle_anything_main.rs"]
        .iter()
        .map(PathBuf::from)
        .collect();
    for file in package_files(&package_dir, &dir) {
        if kept.contains(&file) {
            continue;
        }
        let mut text = std::fs::read(package_dir.join(&file))?;
        if file == root || file == original {
            let mut source = String::from_utf8(text)
                .with_context(|| format!("{} isn't UTF-8", file.display()))?;
            if file == root {
                source = with_std(&source);
            }
            if file == original {
                source.push_str(
                    "\n\n#[allow(warnings, clippy::all)]\npub mod rattle_anything_harness {\n#[allow(unused_imports)]\nuse std::{prelude::rust_2021::*, format, print, println, eprintln, vec, panic, write, writeln};\n",
                );
                source.push_str(harness);
                // A symbol of its own, since the modules on the way here may be private.
                source.push_str(
                    "\n#[unsafe(no_mangle)]\npub extern \"C-unwind\" fn rattle_anything_original_main() {\n    main()\n}\n}\n",
                );
            }
            text = source.into_bytes();
        }
        write_if_changed(&copy.join(&file), &text)?;
        kept.insert(file);
    }
    // A file that the package no longer has could still be a module of the copy.
    for file in package_files(&copy, &dir.join("none")) {
        if !kept.contains(&file) {
            std::fs::remove_file(copy.join(file))?;
        }
    }
    write_if_changed(
        &copy.join("Cargo.toml"),
        manifest(
            &package,
            &root.display().to_string(),
            build_script.as_deref(),
        )?
        .as_bytes(),
    )?;
    let lock = workspace.join("Cargo.lock");
    if lock.is_file() && !copy.join("Cargo.lock").exists() {
        std::fs::copy(&lock, copy.join("Cargo.lock"))?;
    }
    write_if_changed(
        &copy.join("rattle_anything_main.rs"),
        b"use rattle_anything_crate as _;\n\nunsafe extern \"C-unwind\" {\n    fn rattle_anything_original_main();\n}\n\nfn main() {\n    unsafe { rattle_anything_original_main() }\n}\n",
    )?;
    let mut cargo = Command::new("cargo");
    cargo
        .args(["build", "--release", "--quiet"])
        .arg("--target-dir")
        .arg(dir.join("target"))
        .env_remove("CARGO_BUILD_TARGET")
        .current_dir(&copy);
    let mut flags = String::from("--cap-lints=allow");
    let mut out = dir.join("target");
    if watch {
        for f in crate::runners::RUST_COVER {
            flags.push(' ');
            flags.push_str(f);
        }
        // Named, so that build scripts and macros are built without those flags.
        let host = host()?;
        cargo.args(["--target", &host]);
        cargo.env("CARGO_PROFILE_RELEASE_OPT_LEVEL", "0");
        // Else cargo strips it, whatever the flags say.
        cargo.env("CARGO_PROFILE_RELEASE_DEBUG", "true");
        out.push(host);
    }
    run_compiler(cargo.env("RUSTFLAGS", flags), "cargo build")?;
    Ok(Some(out.join("release/rattle-anything-original")))
}

/// The kind of machine that rustc builds for unless told otherwise.
fn host() -> Result<String> {
    let out = Command::new("rustc").arg("-vV").output()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|l| l.strip_prefix("host: ").map(String::from))
        .context("rustc doesn't say which machine it builds for")
}

/// Where `build_rust_in_crate` puts its copy of the original.
pub fn copy_of(path: &Path, dir: &Path) -> Option<PathBuf> {
    let path = std::fs::canonicalize(path).ok()?;
    let package = above(path.parent()?, "Cargo.toml")?;
    Some(dir.join("crate").join(path.strip_prefix(package).ok()?))
}
