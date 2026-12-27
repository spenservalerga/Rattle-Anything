//! A bridged unit: a Rattle crate plus `rattle-anything.json`, which names the original and the
//! verification level that the port aims for.

use crate::sig::Signature;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::{Path, PathBuf};

pub const MANIFEST: &str = "rattle-anything.json";
pub const STATE_DIR: &str = ".rattle-anything";

/// The verification ladder. Each rung keeps everything below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Level {
    /// The Rust dialect (`.rs`): Rattle proves memory safety with no contracts. It may panic.
    Safe,
    /// Plain Rattle with `#[never_panics]`: no overflow, no bad index, no panic.
    PanicFree,
    /// `#[total]`: also terminates.
    Total,
    /// `#[total]` and an `ensures` against a spec in AnTT: functional correctness.
    Correct,
}

impl Level {
    pub fn parse(s: &str) -> Result<Level> {
        Ok(match s {
            "0" | "safe" => Level::Safe,
            "1" | "panic-free" | "never-panics" => Level::PanicFree,
            "2" | "total" => Level::Total,
            "3" | "correct" => Level::Correct,
            other => bail!("unknown level `{other}`: use safe, panic-free, total or correct (0-3)"),
        })
    }

    pub fn number(self) -> u8 {
        self as u8
    }

    pub fn name(self) -> &'static str {
        match self {
            Level::Safe => "safe",
            Level::PanicFree => "panic-free",
            Level::Total => "total",
            Level::Correct => "correct",
        }
    }

    pub fn claim(self) -> &'static str {
        match self {
            Level::Safe => "no undefined behavior (memory safe); may panic or loop",
            Level::PanicFree => "no undefined behavior, no overflow, no bad index, no panic",
            Level::Total => "no panic, and it always returns",
            Level::Correct => "always returns, and its result meets the spec",
        }
    }

    pub fn file(self) -> &'static str {
        if self == Level::Safe {
            "src/lib.rs"
        } else {
            "src/lib.rt"
        }
    }
}

impl fmt::Display for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "L{} {}", self.number(), self.name())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Original {
    /// python, typescript, javascript, rust, or cmd
    pub lang: String,
    /// The original's file, relative to the crate when it was given relative.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub function: String,
    /// A command that speaks the wire format, for any other language.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cmd: Option<Vec<String>>,
    /// For a whole program: the command that runs it, where `{original}` is the file and
    /// `{binary}` a Rust original compiled first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<Vec<String>>,
    /// For a whole program: the argument lists that generated inputs are tried with.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<Vec<String>>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Lock {
    pub hash: String,
    /// The contract as it was reviewed.
    pub contract: String,
    /// Recorded inputs where the original fails or its value doesn't fit, that the port may
    /// leave out of its domain. Only the user sets this.
    #[serde(default)]
    pub accepted_excluded: usize,
    #[serde(default)]
    pub axioms: Vec<String>,
    /// The same as `accepted_excluded`, for each unit after the first, by name.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub accepted_units: std::collections::BTreeMap<String, usize>,
    /// What each unit is compared with, as it was reviewed (`gate::reference`).
    #[serde(default)]
    pub reference: String,
    /// A hash of the rest of the lock, so that an edit to it shows.
    #[serde(default)]
    pub seal: String,
    /// Recorded inputs that the original answers but a unit's `requires` isn't shown to allow,
    /// by unit. Only the user sets this.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub accepted_refused: std::collections::BTreeMap<String, usize>,
    /// An OpenSSH signature of this lock (`sign::statement`), if someone signed it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub signature: String,
}

/// A function of the original and its port, after the project's first.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct UnitSpec {
    pub unit: String,
    pub signature: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub types: Vec<String>,
    pub original: Original,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub version: u32,
    pub unit: String,
    pub signature: String,
    /// Declarations of the structs the signature names, in Rust syntax.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub types: Vec<String>,
    pub level: Level,
    pub original: Original,
    /// The folder that holds Rattle's repository (with `rattle/` and `antt/`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rattle_home: Option<String>,
    pub seed: u64,
    pub cases: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock: Option<Lock>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dependencies: Option<crate::dependencies::Tracking>,
    /// The functions ported in the same crate, after the first. The first stays in the fields
    /// above, so a one-function manifest reads as before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub units: Vec<UnitSpec>,
}

#[derive(Clone)]
pub struct Project {
    pub dir: PathBuf,
    pub manifest: Manifest,
    /// Which unit this is a view of: 0 for the first, whose fields the manifest holds, else
    /// the index in `units` plus one. A view's manifest holds that unit in the first fields.
    pub sel: usize,
    /// For a view of a later unit: the manifest as saved.
    pub base: Option<Box<Manifest>>,
}

impl Project {
    pub fn load(dir: &Path) -> Result<Project> {
        let path = dir.join(MANIFEST);
        let text = std::fs::read_to_string(&path).with_context(|| {
            format!(
                "no {MANIFEST} in {}: run `rattle-anything bridge` first",
                dir.display()
            )
        })?;
        let manifest: Manifest =
            serde_json::from_str(&text).with_context(|| format!("reading {}", path.display()))?;
        Ok(Project {
            dir: dir.to_path_buf(),
            manifest,
            sel: 0,
            base: None,
        })
    }

    /// Every unit, the first one first.
    pub fn all_units(&self) -> Vec<UnitSpec> {
        let m = self.base.as_deref().unwrap_or(&self.manifest);
        let mut v = vec![UnitSpec {
            unit: m.unit.clone(),
            signature: m.signature.clone(),
            types: m.types.clone(),
            original: m.original.clone(),
        }];
        v.extend(m.units.iter().cloned());
        v
    }

    pub fn is_multi(&self) -> bool {
        !self
            .base
            .as_deref()
            .unwrap_or(&self.manifest)
            .units
            .is_empty()
    }

    /// Every unit's signature, in order.
    pub fn all_sigs(&self) -> Result<Vec<Signature>> {
        self.all_units()
            .iter()
            .map(|u| {
                let env = crate::sig::parse_decls(&u.types)?;
                let sig = Signature::parse_with(&u.signature, &env)
                    .with_context(|| format!("in the signature of `{}`", u.unit))?;
                Ok(match u.original.program {
                    Some(_) => sig.of_program(),
                    None => sig,
                })
            })
            .collect()
    }

    /// A view of one unit. Commands that work on one function at a time (record, diff,
    /// mutate) take views; the manifest is saved only from the whole project.
    pub fn view(&self, index: usize) -> Project {
        let base = self.base.as_deref().unwrap_or(&self.manifest);
        if index == 0 {
            return Project {
                dir: self.dir.clone(),
                manifest: base.clone(),
                sel: 0,
                base: None,
            };
        }
        let u = &base.units[index - 1];
        let mut m = base.clone();
        m.unit = u.unit.clone();
        m.signature = u.signature.clone();
        m.types = u.types.clone();
        m.original = u.original.clone();
        Project {
            dir: self.dir.clone(),
            manifest: m,
            sel: index,
            base: Some(Box::new(base.clone())),
        }
    }

    /// Views of the named unit, or of every unit.
    pub fn views(&self, unit: Option<&str>) -> Result<Vec<Project>> {
        let all = self.all_units();
        match unit {
            None => Ok((0..all.len()).map(|i| self.view(i)).collect()),
            Some(name) => match all.iter().position(|u| u.unit == name) {
                Some(i) => Ok(vec![self.view(i)]),
                None => bail!(
                    "no unit `{name}` in {}: it has {}",
                    self.dir.display(),
                    all.iter()
                        .map(|u| format!("`{}`", u.unit))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            },
        }
    }

    /// The first line a multi-unit harness reads, to call this view's function.
    pub fn unit_line(&self) -> Option<String> {
        self.is_multi()
            .then(|| format!("#unit {}\n", self.manifest.unit))
    }

    /// How many recorded failures the user accepted for this view's unit.
    pub fn accepted_excluded(&self) -> usize {
        let Some(lock) = &self.manifest.lock else {
            return 0;
        };
        if self.sel == 0 {
            lock.accepted_excluded
        } else {
            lock.accepted_units
                .get(&self.manifest.unit)
                .copied()
                .unwrap_or(0)
        }
    }

    /// How many answered inputs the user let this view's `requires` refuse.
    pub fn accepted_refused(&self) -> usize {
        self.manifest
            .lock
            .as_ref()
            .and_then(|l| l.accepted_refused.get(&self.manifest.unit))
            .copied()
            .unwrap_or(0)
    }

    pub fn save(&self) -> Result<()> {
        if self.sel != 0 {
            bail!("internal error: a unit's view can't save the manifest");
        }
        let text = serde_json::to_string_pretty(&self.manifest)? + "\n";
        std::fs::write(self.dir.join(MANIFEST), text)?;
        Ok(())
    }

    /// Adds argument lists to the program units named (or every program unit), once each.
    /// A unit that had none was run with no arguments, so it keeps that as a list of its own.
    pub fn add_program_args(&mut self, unit: Option<&str>, lists: &[Vec<String>]) -> Result<()> {
        if self.sel != 0 {
            bail!("internal error: a unit's view can't change the manifest");
        }
        let names: Vec<String> = self
            .views(unit)?
            .iter()
            .filter(|v| v.is_program())
            .map(|v| v.manifest.unit.clone())
            .collect();
        if names.is_empty() {
            bail!(
                "--args is for whole programs, and {} has none: a function's inputs come from its signature, or from --inputs",
                match unit {
                    Some(u) => format!("unit `{u}`"),
                    None => self.dir.display().to_string(),
                }
            );
        }
        let add = |o: &mut Original| {
            if o.args.is_empty() {
                o.args.push(Vec::new());
            }
            for l in lists {
                if !o.args.contains(l) {
                    o.args.push(l.clone());
                }
            }
        };
        let m = &mut self.manifest;
        if names.contains(&m.unit) {
            add(&mut m.original);
        }
        for u in &mut m.units {
            if names.contains(&u.unit) {
                add(&mut u.original);
            }
        }
        Ok(())
    }

    pub fn sig(&self) -> Result<Signature> {
        let env = crate::sig::parse_decls(&self.manifest.types)?;
        let sig = Signature::parse_with(&self.manifest.signature, &env)?;
        Ok(if self.is_program() {
            sig.of_program()
        } else {
            sig
        })
    }

    pub fn state(&self) -> PathBuf {
        self.dir.join(STATE_DIR)
    }

    /// The first unit's cases are in `cases.jsonl`, each other unit's in `cases-NAME.jsonl`.
    pub fn cases_path(&self) -> PathBuf {
        if self.sel == 0 {
            self.state().join("cases.jsonl")
        } else {
            self.state()
                .join(format!("cases-{}.jsonl", self.manifest.unit))
        }
    }

    /// The port's root file: `src/lib.rt` or `src/lib.rs`, whichever exists.
    pub fn port_root(&self) -> Result<PathBuf> {
        for f in ["src/lib.rt", "src/lib.rs"] {
            let p = self.dir.join(f);
            if p.exists() {
                return Ok(p);
            }
        }
        bail!("no src/lib.rt or src/lib.rs in {}", self.dir.display())
    }

    /// Whether this unit is a whole program (stdin and arguments in, stdout and status out).
    /// Every function that the contract is on, in the units' order.
    pub fn functions(&self) -> Result<Vec<Signature>> {
        Ok(self
            .all_sigs()?
            .iter()
            .flat_map(Signature::functions)
            .collect())
    }

    pub fn is_program(&self) -> bool {
        self.manifest.original.program.is_some()
    }

    pub fn original_path(&self) -> Option<PathBuf> {
        let p = self.manifest.original.path.as_ref()?;
        let p = Path::new(p);
        Some(if p.is_absolute() {
            p.to_path_buf()
        } else {
            self.dir.join(p)
        })
    }

    pub fn rattle_home(&self) -> Option<PathBuf> {
        self.manifest
            .rattle_home
            .as_ref()
            .map(PathBuf::from)
            .or_else(crate::toolchain::rattle_home)
    }
}

/// `path` relative to `base` if it is inside or near it, else absolute.
pub fn relative_to(path: &Path, base: &Path) -> String {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let base = std::fs::canonicalize(base).unwrap_or_else(|_| base.to_path_buf());
    let pc: Vec<_> = path.components().collect();
    let bc: Vec<_> = base.components().collect();
    let common = pc.iter().zip(&bc).take_while(|(a, b)| a == b).count();
    if common < 2 || bc.len() - common > 4 {
        return path.display().to_string();
    }
    let mut out = PathBuf::new();
    for _ in common..bc.len() {
        out.push("..");
    }
    for c in &pc[common..] {
        out.push(c);
    }
    out.display().to_string()
}
