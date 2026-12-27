//! Signed evidence is a statement from a trusted verifier, never a substitute for running the gate.
use crate::{check::Report, evidence, gate, project::Project, sign};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};

const FORMAT: &str = "rattle-anything/evidence-v1";
const NAMESPACE: &str = "rattle-anything-evidence";

#[derive(clap::Args)]
pub struct Strict {
    /// Require Rattle and a current contract signed by an externally trusted key.
    #[arg(long)]
    pub strict: bool,
    /// Write a new signed evidence file only on strict success.
    #[arg(long, requires_all=["strict","report_key"])]
    pub bundle: Option<PathBuf>,
    /// OpenSSH key for the verifier, outside the project.
    #[arg(long, requires = "bundle")]
    pub report_key: Option<PathBuf>,
    /// Expected SHA-256 of the preceding signed file (omit for the first).
    #[arg(long, requires = "bundle")]
    pub previous: Option<String>,
}

#[derive(clap::Args)]
pub struct Verify {
    /// Current port matching the last report.
    dir: PathBuf,
    /// Signed files in order from the first to the latest.
    #[arg(required = true)]
    files: Vec<PathBuf>,
    /// SHA-256 of the last file from an independent trusted record.
    #[arg(long)]
    head: String,
    /// Trusted contract signers.
    #[arg(long)]
    signers: PathBuf,
    /// Trusted verifier keys.
    #[arg(long)]
    report_signers: PathBuf,
}

pub fn require_contract(project: &Project, signers: Option<&Path>) -> Result<()> {
    let keys =
        signers.context("strict verification requires --signers or RATTLE_ANYTHING_SIGNERS")?;
    ensure!(
        matches!(gate::lock_state(project)?, gate::LockState::Matches),
        "strict verification requires a matching signed contract lock"
    );
    let signed = sign::check(project, Some(keys))?;
    ensure!(signed.ok, "strict verification: {}", signed.text);
    Ok(())
}

fn canonical(mut value: Value) -> Result<String> {
    value.sort_all_objects();
    Ok(serde_json::to_string(&value)? + "\n")
}

fn valid_digest(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn check_report(report: &Value) -> Result<()> {
    ensure!(
        report["passed"] == true && report["runner"] == "rattle",
        "expected a passing Rattle report"
    );
    let steps = report["steps"].as_array().context("missing gate steps")?;
    for name in [
        "contract", "proofs", "level", "lint", "recorded", "held-out",
    ] {
        ensure!(
            steps
                .iter()
                .any(|step| step["name"] == name && step["status"] == "pass"),
            "missing successful {name} step"
        );
    }
    ensure!(
        !steps.iter().any(|step| step["status"] == "fail"),
        "failed gate step"
    );
    Ok(())
}

pub fn publish(
    project: &Project,
    report: &mut Report,
    opts: Strict,
    held_out: usize,
) -> Result<()> {
    let Some(file) = opts.bundle else {
        return Ok(());
    };
    ensure!(report.ok, "cannot sign a failed gate");
    check_report(&report.json)?;
    let key = opts.report_key.context("missing --report-key")?;
    sign::outside(project, &key)?;
    if let Some(hash) = &opts.previous {
        ensure!(valid_digest(hash), "invalid previous digest");
    }
    let lock = project.manifest.lock.as_ref().context("missing lock")?;
    let payload = json!({
        "format":FORMAT, "previous":opts.previous,
        "cli":env!("CARGO_PKG_VERSION"), "requested_held_out":held_out,
        "pinned_toolchain":include_str!("../toolchain/rattle.lock"),
        "contract":sign::statement(project,lock),"approval":lock.signature,
        "report":report.json
    });
    let signature = sign::sign_text(&canonical(payload.clone())?, &key, NAMESPACE)?;
    let data = canonical(json!({"payload":payload,"signature":signature}))?;
    let mut open = std::fs::OpenOptions::new();
    open.create_new(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    let mut out = open
        .open(&file)
        .with_context(|| format!("creating new bundle {}", file.display()))?;
    out.write_all(data.as_bytes())?;
    out.sync_all()?;
    let head = gate::hash(&data);
    report.text.push_str(&format!("Evidence SHA-256 {head}\n"));
    report.json["evidence_head"] = json!(head);
    Ok(())
}

fn history(files: &[PathBuf], head: &str, keys: &str, approvers: &str) -> Result<Value> {
    let mut previous = Value::Null;
    let mut latest = Value::Null;
    for file in files {
        let data = std::fs::read_to_string(file)?;
        let envelope: Value = serde_json::from_str(&data)?;
        ensure!(
            canonical(envelope.clone())? == data
                && envelope.as_object().is_some_and(|m| m.len() == 2),
            "noncanonical evidence"
        );
        let payload = &envelope["payload"];
        ensure!(
            payload["format"] == FORMAT && payload.get("previous") == Some(&previous),
            "wrong evidence format or broken chain"
        );
        let signature = envelope["signature"]
            .as_str()
            .context("missing report signature")?;
        ensure!(
            sign::trusted(&canonical(payload.clone())?, signature, keys, NAMESPACE)?.is_some(),
            "untrusted report signature"
        );
        let contract = payload["contract"].as_str().context("missing contract")?;
        let approval = payload["approval"]
            .as_str()
            .context("missing contract signature")?;
        ensure!(
            sign::trusted(contract, approval, approvers, sign::NAMESPACE)?.is_some(),
            "untrusted contract signature"
        );
        check_report(&payload["report"])?;
        previous = json!(gate::hash(&data));
        latest = payload.clone();
    }
    ensure!(
        valid_digest(head) && previous == head,
        "evidence head does not match the trusted digest"
    );
    Ok(latest)
}

pub fn verify(args: Verify) -> Result<Report> {
    let project = Project::load(&args.dir)?;
    let keys = sign::read_signers(&project, &args.report_signers)?;
    let approvers = sign::read_signers(&project, &args.signers)?;
    let latest = history(&args.files, &args.head, &keys, &approvers)?;
    require_contract(&project, Some(&args.signers))?;
    let lock = project.manifest.lock.as_ref().context("missing lock")?;
    ensure!(
        latest["contract"] == sign::statement(&project, lock)
            && latest["approval"] == lock.signature
            && latest["report"]["fingerprint"] == evidence::fingerprint(&project)?
            && latest["cli"] == env!("CARGO_PKG_VERSION")
            && latest["pinned_toolchain"] == include_str!("../toolchain/rattle.lock"),
        "latest evidence does not match the current project or CLI"
    );
    Ok(Report {
        ok: true,
        text: format!(
            "Verified {} signed record(s) against this snapshot. No proofs were rerun.\n",
            args.files.len()
        ),
        json: json!({"records":args.files.len(),"head":args.head,"fingerprint":latest["report"]["fingerprint"]}),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_data_has_one_encoding() {
        let a = json!({"z":[{"b":2,"a":1}],"a":0});
        let b = json!({"a":0,"z":[{"a":1,"b":2}]});
        assert_eq!(canonical(a).unwrap(), canonical(b).unwrap());
        assert!(!valid_digest(&"0".repeat(63)));
        assert!(!valid_digest(&"x".repeat(64)));
    }

    #[test]
    fn report_validation_rejects_previews_and_partial_results() {
        let mut report = json!({"passed":true,"runner":"preview","steps":[]});
        assert!(check_report(&report).is_err());
        report["runner"] = json!("rattle");
        assert!(check_report(&report).is_err());
        report["passed"] = json!(false);
        assert!(check_report(&report).is_err());
    }
}
