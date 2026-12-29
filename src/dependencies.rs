//! Optional local inputs to the comparison. Discovery never runs a package manager.
//! Store the selection and sorted file hashes in the signed comparison itself.
use crate::check::Report;
use crate::project::{MANIFEST, Project, relative_to};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Tracking {
    #[serde(default)]
    auto: bool,
    #[serde(default)]
    include: BTreeSet<String>,
}

pub fn track(p: &mut Project, auto: bool, paths: Vec<PathBuf>) -> Result<Report> {
    let mut include = BTreeSet::new();
    for path in paths {
        ensure!(path.is_file(), "not a file: {}", path.display());
        ensure!(
            !path.is_symlink(),
            "name the actual file behind {}",
            path.display()
        );
        ensure!(path.to_str().is_some(), "dependency path is not UTF-8");
        ensure!(
            fs::canonicalize(&path)? != fs::canonicalize(p.dir.join(MANIFEST))?,
            "the port manifest contains the lock and cannot track itself"
        );
        include.insert(relative_to(&path, &p.dir));
    }
    p.manifest.dependencies = (auto || !include.is_empty()).then_some(Tracking { auto, include });
    let mut text =
        String::from("Dependency selection replaced. Review the contract before locking it.\n");
    let mut snapshot = String::new();
    append(p, &mut snapshot, true)?;
    let dependencies = describe(p, &snapshot, &mut text)?;
    p.save()?;
    Ok(Report {
        ok: true,
        text,
        json: json!({"tracking":p.manifest.dependencies,"dependencies":dependencies}),
    })
}

fn markers(lang: &str) -> &'static [&'static str] {
    match lang {
        "rust" => &["Cargo.toml"],
        "go" => &["go.mod", "go.work"],
        "javascript" | "typescript" => &["package.json", "tsconfig.json"],
        "python" => &[
            "pyproject.toml",
            "setup.py",
            "setup.cfg",
            "requirements.txt",
            "Pipfile",
        ],
        "c" => &["CMakeLists.txt", "Makefile", "meson.build"],
        _ => &[],
    }
}

fn relevant(lang: &str, path: &Path) -> bool {
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
    markers(lang).contains(&name)
        || match lang {
            "rust" => {
                ext == "rs"
                    || matches!(
                        name,
                        "Cargo.lock" | "rust-toolchain" | "rust-toolchain.toml"
                    )
                    || (matches!(name, "config" | "config.toml")
                        && path.parent().is_some_and(|p| p.ends_with(".cargo")))
            }
            "go" => {
                matches!(ext, "go" | "s" | "S" | "c" | "h")
                    || matches!(name, "go.sum" | "go.work.sum")
            }
            "javascript" | "typescript" => {
                matches!(
                    ext,
                    "js" | "jsx" | "cjs" | "mjs" | "ts" | "tsx" | "cts" | "mts" | "json"
                ) || matches!(
                    name,
                    "yarn.lock"
                        | "pnpm-workspace.yaml"
                        | "pnpm-lock.yaml"
                        | "bun.lock"
                        | "bun.lockb"
                )
            }
            "python" => {
                matches!(ext, "py" | "pyi")
                    || matches!(name, "Pipfile.lock" | "poetry.lock" | "uv.lock")
                    || (name.starts_with("requirements") && name.ends_with(".txt"))
            }
            "c" => matches!(ext, "h" | "c" | "inc" | "inl" | "cmake" | "mk"),
            _ => false,
        }
}

// Stop at the checkout boundary. Prefer a containing workspace over a member.
// A loose file only brings in its immediate siblings.
fn root(parent: &Path, lang: &str) -> Result<(PathBuf, bool)> {
    let mut package = None;
    for dir in parent.ancestors() {
        if dir.parent().is_none() {
            break;
        }
        if package.is_none() && markers(lang).iter().any(|name| dir.join(name).is_file()) {
            package = Some(dir);
        }
        let workspace = match lang {
            "rust" if dir.join("Cargo.toml").is_file() => {
                let file = fs::read_to_string(dir.join("Cargo.toml"))?;
                file.parse::<toml_edit::DocumentMut>()?
                    .contains_key("workspace")
            }
            "go" => dir.join("go.work").is_file(),
            "javascript" | "typescript" => {
                dir.join("pnpm-workspace.yaml").is_file()
                    || (dir.join("package.json").is_file()
                        && serde_json::from_slice::<Value>(&fs::read(dir.join("package.json"))?)?
                            .get("workspaces")
                            .is_some())
            }
            _ => false,
        };
        if workspace {
            return Ok((dir.to_owned(), true));
        }
        if dir.join(".git").exists() {
            break;
        }
    }
    if let Some(package) = package {
        return Ok((package.to_owned(), true));
    }
    let mut loose = parent;
    if lang == "python" {
        while loose.join("__init__.py").is_file()
            && loose
                .parent()
                .is_some_and(|p| p.join("__init__.py").is_file())
        {
            loose = loose.parent().unwrap();
        }
    }
    Ok((
        loose.to_owned(),
        lang == "python" && loose.join("__init__.py").is_file(),
    ))
}

fn walk(
    port: &Path,
    dir: &Path,
    lang: &str,
    recurse: bool,
    out: &mut BTreeSet<String>,
) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("scanning {}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_dir() && recurse && path != port {
            if matches!(
                entry.file_name().to_str(),
                Some(
                    ".git"
                        | "target"
                        | "node_modules"
                        | "dist"
                        | "__pycache__"
                        | ".venv"
                        | "venv"
                        | ".rattle-anything"
                        | ".next"
                        | ".tox"
                )
            ) {
                continue;
            }
            walk(port, &path, lang, true, out)?;
        } else if relevant(lang, &path) && (kind.is_file() || kind.is_symlink()) {
            ensure!(
                kind.is_file(),
                "dependency must be a regular file: {}",
                path.display()
            );
            ensure!(path.to_str().is_some(), "dependency path is not UTF-8");
            out.insert(relative_to(&path, port));
        }
    }
    Ok(())
}

const PREFIX: &str = "  dependency: ";
pub fn append(p: &Project, text: &mut String, strict: bool) -> Result<()> {
    let Some(selection) = &p.manifest.dependencies else {
        return Ok(());
    };
    let mut paths = selection.include.clone();
    if selection.auto {
        let port = fs::canonicalize(&p.dir)?;
        let mut roots = BTreeSet::new();
        for view in p.views(None)? {
            let lang = view.manifest.original.lang.clone();
            if markers(&lang).is_empty() {
                continue;
            }
            if let Some(path) = view.original_path() {
                ensure!(
                    !strict || path.is_file(),
                    "missing original: {}",
                    path.display()
                );
                let parent = fs::canonicalize(path.parent().context("no original directory")?)?;
                let (dir, recursive) = root(&parent, &lang)?;
                ensure!(
                    dir != port && !(parent.starts_with(&port) && port.starts_with(&dir)),
                    "the port overlaps the original package. Use --include for its dependencies"
                );
                roots.insert((dir, lang, recursive));
            }
        }
        ensure!(
            !roots.is_empty(),
            "no local package to discover. Use --include FILE"
        );
        for (dir, lang, recursive) in roots {
            walk(&port, &dir, &lang, recursive, &mut paths)?;
        }
    }
    writeln!(text, "  tracking: {}", serde_json::to_string(selection)?)?;
    for name in paths {
        let path = p.dir.join(&name);
        let digest = if !path.try_exists()? && !strict {
            "missing".to_string()
        } else {
            ensure!(
                path.is_file() && !path.is_symlink(),
                "missing or invalid dependency: {name}"
            );
            crate::checksum::file(&path)?
        };
        writeln!(text, "{PREFIX}{}", serde_json::to_string(&(name, digest))?)?;
    }
    Ok(())
}

fn files(snapshot: &str) -> Result<BTreeMap<String, String>> {
    snapshot
        .lines()
        .filter_map(|s| s.strip_prefix(PREFIX))
        .map(|row| Ok(serde_json::from_str(row)?))
        .collect()
}

pub fn review(p: &Project, text: &mut String) -> Result<Value> {
    let mut snapshot = String::new();
    append(p, &mut snapshot, false)?;
    describe(p, &snapshot, text)
}

/// The local files that the originals name in their source and the lock says nothing of, relative to the port.
pub fn untracked(p: &Project) -> Result<Vec<String>> {
    let mut snapshot = String::new();
    append(p, &mut snapshot, false)?;
    let real = |path: PathBuf| fs::canonicalize(&path).unwrap_or(path);
    let mut covered: BTreeSet<PathBuf> = files(&snapshot)?
        .into_keys()
        .map(|name| real(p.dir.join(name)))
        .collect();
    let mut originals = BTreeSet::new();
    for view in p.views(None)? {
        originals.extend(view.original_path().map(real));
        let o = &view.manifest.original;
        for word in o.cmd.iter().chain(&o.program).flatten() {
            let path = p.dir.join(word);
            if Path::new(word).is_relative() && path.is_file() {
                originals.insert(real(path));
            }
        }
    }
    covered.extend(originals.iter().cloned());
    let needed: BTreeSet<PathBuf> = originals
        .iter()
        .flat_map(|path| crate::imports::local_files(path))
        .collect();
    Ok(needed
        .difference(&covered)
        .map(|path| relative_to(path, &p.dir))
        .collect())
}

/// Those files as a list for a sentence.
pub fn named(files: &[String]) -> String {
    const MOST: usize = 10;
    let mut text = files
        .iter()
        .take(MOST)
        .map(|f| format!("`{f}`"))
        .collect::<Vec<_>>()
        .join(", ");
    if files.len() > MOST {
        let _ = write!(text, " and {} more", files.len() - MOST);
    }
    text
}

fn describe(p: &Project, snapshot: &str, text: &mut String) -> Result<Value> {
    let lock = p.manifest.lock.as_ref();
    let before = files(lock.map_or("", |l| &l.reference))?;
    let now = files(snapshot)?;
    let mut rows = Vec::new();
    if p.manifest.dependencies.is_some() || !before.is_empty() {
        writeln!(text, "\n## Local dependencies\n")?;
        if let Some(tracking) = &p.manifest.dependencies {
            writeln!(
                text,
                "Automatic discovery is {} with {} explicit files.\n",
                if tracking.auto { "on" } else { "off" },
                tracking.include.len()
            )?;
        } else {
            writeln!(text, "Dependency tracking is off.\n")?;
        }
        for path in before.keys().chain(now.keys()).collect::<BTreeSet<_>>() {
            let old = before.get(path);
            let current = now.get(path).filter(|v| v.as_str() != "missing");
            let state = match (old, current) {
                (_, None) => "removed",
                (None, _) if lock.is_none() => "selected",
                (None, _) => "added",
                _ if old == current => "unchanged",
                _ => "modified",
            };
            writeln!(text, "- {state} {}", serde_json::to_string(path)?)?;
            rows.push(json!({"path":path,"state":state,"sha256":current,"previous_sha256":old}));
        }
        writeln!(text)?;
    }
    Ok(Value::Array(rows))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discovers_local_packages_and_ignores_outputs() -> Result<()> {
        for (lang, manifest, source, other) in [
            ("rust", "Cargo.toml", "src/main.rs", "Cargo.lock"),
            ("go", "go.mod", "pkg/code.go", "go.sum"),
            ("python", "pyproject.toml", "pkg/code.py", "uv.lock"),
            ("typescript", "package.json", "src/main.ts", "lib/util.js"),
            (
                "javascript",
                "package.json",
                "src/main.js",
                "package-lock.json",
            ),
            ("c", "Makefile", "src/main.c", "include/util.h"),
        ] {
            let tmp = tempfile::tempdir()?;
            let base = tmp.path().canonicalize()?;
            let port = base.join("port");
            for name in [
                manifest,
                source,
                other,
                "node_modules/tool.js",
                "target/test.rs",
                "port/test.json",
                "port/test.rs",
                "port/test.go",
                "port/test.py",
                "port/test.c",
            ] {
                let path = base.join(name);
                fs::create_dir_all(path.parent().unwrap())?;
                fs::write(path, if name == "package.json" { "{}" } else { "" })?;
            }
            fs::create_dir(base.join(".git"))?;
            let (dir, recurse) = root(base.join(source).parent().unwrap(), lang)?;
            let mut paths = BTreeSet::new();
            walk(&port, &dir, lang, recurse, &mut paths)?;
            assert_eq!(
                paths,
                [manifest, source, other]
                    .into_iter()
                    .map(|s| format!("../{s}"))
                    .collect(),
                "{lang}"
            );
        }
        Ok(())
    }
}
