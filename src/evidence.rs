//! Saved results describe one snapshot of a port. They are local history, never proof.
use crate::project::{MANIFEST, Project};
use crate::{gate, lint};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const ROOT_FILES: [&str; 3] = ["BUILD.bazel", "MODULE.bazel", ".bazelrc"];
const TREES: [&str; 6] = ["src", "specs", "lemmas", "proofs", "shell", "harness"];

/// Strict reports must not change the snapshot after it has been signed.
/// Resolve the existing parent, since the output file must be new.
pub fn check_outputs(dir: &Path, bundle: Option<&Path>, junit: Option<&Path>) -> Result<()> {
    let mut outputs = Vec::new();
    for file in [bundle, junit].into_iter().flatten() {
        let name = file.file_name().context("expected a report filename")?;
        let parent = file
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .canonicalize()?;
        let path = parent.join(name);
        ensure!(
            !outputs.contains(&path),
            "bundle and JUnit outputs must be distinct"
        );
        ensure!(
            std::fs::symlink_metadata(&path).is_err(),
            "strict output already exists: {}",
            path.display()
        );
        outputs.push(path);
    }
    if outputs.is_empty() || !dir.try_exists()? {
        return Ok(());
    }
    let root = dir.canonicalize()?;
    let mut trees: Vec<_> = TREES.map(|sub| root.join(sub)).into();
    let mut visited = std::collections::HashSet::<PathBuf>::new();
    // Follow the same directory aliases as files_under, including nested links.
    while let Some(tree) = trees.pop() {
        if !tree.is_dir() {
            continue;
        }
        let real = tree.canonicalize()?;
        ensure!(
            !outputs.iter().any(|out| out.starts_with(&real)),
            "strict output would change the snapshot under {}",
            tree.display()
        );
        if visited.insert(real) {
            for entry in std::fs::read_dir(tree)? {
                let path = entry?.path();
                if path.is_dir() {
                    trees.push(path);
                }
            }
        }
    }
    let state = root.join(crate::project::STATE_DIR);
    let state = if state.try_exists()? {
        state.canonicalize()?
    } else {
        state
    };
    for path in outputs {
        ensure!(
            !ROOT_FILES
                .iter()
                .chain([&MANIFEST])
                .any(|name| path == root.join(name))
                && !(path.parent() == Some(state.as_path())
                    && path
                        .file_name()
                        .is_some_and(|name| name.to_string_lossy().starts_with("cases")
                            && name.to_string_lossy().ends_with(".jsonl"))),
            "strict output would change the snapshot: {}",
            path.display()
        );
    }
    Ok(())
}

/// Take this before running the check. Include names as well as contents so that
/// moving or deleting a file matters even if all surviving timestamps are old.
pub fn fingerprint(project: &Project) -> Result<String> {
    let mut hash = Sha256::new();
    let mut add = |bytes: &[u8]| {
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    };
    add(env!("CARGO_PKG_VERSION").as_bytes());
    // Covers the original files and command scripts for all units.
    add(gate::reference(project)?.as_bytes());
    let mut files = vec![project.dir.join(MANIFEST)];
    for name in ROOT_FILES {
        let path = project.dir.join(name);
        if path.try_exists()? {
            files.push(path);
        }
    }
    for sub in TREES {
        files.extend(lint::files_under(&project.dir.join(sub)));
    }
    for view in project.views(None)? {
        let path = view.cases_path();
        if path.try_exists()? {
            files.push(path);
        }
    }
    for path in files {
        add(path
            .strip_prefix(&project.dir)?
            .as_os_str()
            .as_encoded_bytes());
        add(&std::fs::read(path)?);
    }
    Ok(format!("{:x}", hash.finalize()))
}

pub enum Saved {
    Never,
    Stale,
    Current(Value),
}

impl Saved {
    pub fn read(path: &Path, fingerprint: &str) -> Self {
        let Ok(bytes) = std::fs::read(path) else {
            return Self::Never;
        };
        match serde_json::from_slice::<Value>(&bytes) {
            Ok(value) if value["fingerprint"] == fingerprint => Self::Current(value),
            // Includes older versions that saved no fingerprint.
            _ => Self::Stale,
        }
    }

    pub fn current(&self) -> Option<&Value> {
        match self {
            Self::Current(value) => Some(value),
            _ => None,
        }
    }
}
