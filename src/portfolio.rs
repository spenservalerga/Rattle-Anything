//! Explicit verification inventory for a repository with multiple independent ports.
use crate::{
    assurance,
    check::Report,
    evidence, gate,
    project::{Level, Project},
    runners::PortRunner,
    sign,
};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fmt::Write,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inventory {
    version: u32,
    components: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
enum Entry {
    Port {
        name: String,
        path: PathBuf,
        minimum: String,
    },
    Test {
        name: String,
        argv: Vec<String>,
    },
    Unverified {
        name: String,
        reason: String,
    },
}

impl Entry {
    fn name(&self) -> &str {
        match self {
            Self::Port { name, .. } | Self::Test { name, .. } | Self::Unverified { name, .. } => {
                name
            }
        }
    }
}

#[derive(clap::Args)]
pub struct Options {
    /// Inventory with version 1 and a list of components.
    #[arg(default_value = "rattle-project.json")]
    manifest: PathBuf,
    /// Execute local code from a trusted checkout. Without this, only validate the plan.
    #[arg(long)]
    run: bool,
    /// Fail on unverified entries, test-only entries, or ports without a matching signed lock.
    #[arg(long, requires = "run")]
    strict: bool,
    #[arg(long)]
    signers: Option<PathBuf>,
    #[arg(long, default_value_t = 100)]
    held_out: usize,
}

fn validate(root: &Path, spec: &Inventory) -> Result<()> {
    ensure!(
        spec.version == 1 && !spec.components.is_empty(),
        "expected a nonempty version 1 inventory"
    );
    let mut names = HashSet::new();
    let mut dirs = HashSet::new();
    for item in &spec.components {
        let name = item.name();
        ensure!(
            !name.trim().is_empty() && !name.chars().any(char::is_control) && names.insert(name),
            "invalid or duplicate name {name:?}"
        );
        match item {
            Entry::Port { path, minimum, .. } => {
                Level::parse(minimum)?;
                ensure!(
                    !path.as_os_str().is_empty()
                        && path
                            .components()
                            .all(|p| matches!(p, Component::CurDir | Component::Normal(_))),
                    "port must be relative to the inventory"
                );
                let dir = root
                    .join(path)
                    .canonicalize()
                    .with_context(|| format!("port {name}"))?;
                ensure!(
                    dir.starts_with(root) && dir.is_dir() && dirs.insert(dir),
                    "duplicate port or path outside inventory: {name}"
                );
            }
            Entry::Test { argv, .. } => ensure!(
                argv.first().is_some_and(|a| !a.is_empty())
                    && !argv.iter().any(|s| s.contains('\0')),
                "expected test argv for {name}"
            ),
            Entry::Unverified { reason, .. } => {
                ensure!(!reason.trim().is_empty(), "missing reason for {name}")
            }
        }
    }
    Ok(())
}

fn assess(
    root: &Path,
    item: &Entry,
    opts: &Options,
    keys: Option<&Path>,
) -> Result<(&'static str, bool, Value)> {
    match item {
        Entry::Unverified { reason, .. } => {
            Ok(("unverified", !opts.strict, json!({"reason":reason})))
        }
        Entry::Test { argv, .. } => {
            if opts.strict {
                return Ok((
                    "test-only",
                    false,
                    json!({"error":"strict requires a signed Rattle port"}),
                ));
            }
            let status = Command::new(&argv[0])
                .args(&argv[1..])
                .current_dir(root)
                .stdin(Stdio::null())
                .stdout(std::io::stderr())
                .status()?;
            Ok(("test-only", status.success(), json!({"exit":status.code()})))
        }
        Entry::Port { path, minimum, .. } => {
            let dir = root.join(path).canonicalize()?;
            ensure!(dir.starts_with(root), "port outside inventory");
            let p = Project::load(&dir)?;
            let level = p.manifest.level;
            ensure!(
                level.number() >= Level::parse(minimum)?.number(),
                "port level {level} below minimum {minimum}"
            );
            if opts.strict {
                assurance::require_contract(&p, keys)?;
            }
            let report = gate::gate(
                &p,
                &gate::GateArgs {
                    runner: PortRunner::Rattle,
                    held_out: opts.held_out,
                    accept_excluded: None,
                    signers: keys.map(Path::to_owned),
                },
            )?;
            let state = if !report.ok {
                "gate-failed"
            } else if level == Level::Safe {
                "memory-safety"
            } else {
                "locked-proof"
            };
            Ok((state, report.ok, report.json))
        }
    }
}

pub fn verify(opts: Options) -> Result<Report> {
    let path = opts.manifest.canonicalize()?;
    let root = path.parent().context("expected inventory file")?;
    let original = std::fs::read(&path)?;
    let spec: Inventory = serde_json::from_slice(&original)?;
    validate(root, &spec)?;
    ensure!(opts.held_out > 0, "expected positive held-out count");
    let keys = sign::signers(opts.signers.clone());
    let mut text = String::new();
    let mut rows = Vec::new();
    let mut ok = true;
    let mut gates = 0;
    for item in &spec.components {
        let name = item.name();
        if !opts.run {
            let info = match item {
                Entry::Port { path, minimum, .. } => {
                    json!({"kind":"port","path":path,"minimum":minimum})
                }
                Entry::Test { argv, .. } => json!({"kind":"test","argv":argv}),
                Entry::Unverified { reason, .. } => json!({"kind":"unverified","reason":reason}),
            };
            writeln!(text, "Plan {name} {info}")?;
            rows.push(json!({"name":name,"status":"planned","details":info}));
            continue;
        }
        let (status, passed, detail) = assess(root, item, &opts, keys.as_deref())
            .unwrap_or_else(|err| ("error", false, json!({"error":format!("{err:#}")})));
        ok &= passed;
        if passed && matches!(item, Entry::Port { .. }) {
            gates += 1;
        }
        let note = detail["error"]
            .as_str()
            .or_else(|| detail["reason"].as_str())
            .or_else(|| detail["level"].as_str())
            .unwrap_or_default();
        let mark = if !passed {
            "FAIL"
        } else if status == "unverified" {
            "GAP"
        } else {
            "pass"
        };
        writeln!(text, "{mark} {name} {status} {note}")?;
        let assessed = (status != "unverified" || opts.strict).then_some(passed);
        rows.push(json!({"name":name,"status":status,"ok":assessed,"details":detail}));
    }
    if opts.run {
        ensure!(
            std::fs::read(&path)? == original,
            "inventory changed during verification"
        );
        // A later component can change a port that passed earlier.
        for (item, row) in spec.components.iter().zip(&rows) {
            if let Entry::Port { path, .. } = item
                && row["ok"] == true
            {
                let p = Project::load(&root.join(path))?;
                if opts.strict {
                    assurance::require_contract(&p, keys.as_deref())?;
                }
                ensure!(
                    row["details"]["fingerprint"] == evidence::fingerprint(&p)?,
                    "port changed after verification: {}",
                    item.name()
                );
            }
        }
        ok &= gates > 0;
        writeln!(
            text,
            "{gates}/{} listed components passed a Rattle gate. At least one is required. Unlisted code was not assessed.",
            rows.len()
        )?;
    } else {
        writeln!(
            text,
            "Plan only. Review the checkout before using --run to execute local code."
        )?;
    }
    Ok(Report {
        text,
        ok,
        json: json!({"executed":opts.run,"strict":opts.strict,"gates_passed":gates,"all_listed_gated":opts.run && gates==rows.len(),"components":rows,"passed":opts.run&&ok}),
    })
}
