//! Saved results describe one snapshot of a port. They are local history, never proof.
use crate::project::{MANIFEST, Project};
use crate::{gate, lint};
use anyhow::Result;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::Path;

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
    for name in ["BUILD.bazel", "MODULE.bazel", ".bazelrc"] {
        let path = project.dir.join(name);
        if path.try_exists()? {
            files.push(path);
        }
    }
    for sub in ["src", "specs", "lemmas", "proofs", "shell", "harness"] {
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
