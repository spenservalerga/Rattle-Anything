//! Compare upstream with the approved original and the port on exactly the same inputs.
//! Only stage proposals. Never touch the approval, recording, or evidence of a gate run.
use crate::check::{self, Report};
use crate::gate::{self, LockState};
use crate::project::Project;
use crate::runner::{self, Outcome};
use crate::runners::{self, PortRunner};
use crate::{dependencies, evidence, wire};
use anyhow::{Context, Result, bail, ensure};
use serde_json::json;
use std::collections::HashSet;
use std::fmt::Write;
use std::fs;
use std::path::Path;

pub fn check(p: &Project, output: Option<&Path>) -> Result<Report> {
    if let Some(dir) = output {
        ensure!(
            !dir.try_exists()?,
            "choose a new output directory: {}",
            dir.display()
        );
    }
    let fingerprint = evidence::fingerprint(p)?;
    let changed = match gate::lock_state(p)? {
        LockState::Matches => false,
        LockState::Changed { .. } => true,
        LockState::Broken(reason) => bail!("cannot compare against a broken lock: {reason}"),
        LockState::Missing => bail!("maintenance needs a reviewed, locked baseline"),
    };
    let lock = p.manifest.lock.as_ref().context("missing baseline")?;
    ensure!(
        gate::contract_snapshot(p)? == lock.contract,
        "the port's contract also changed. Review it separately before updating the original"
    );
    let mut text = String::from("Upstream comparison on recorded inputs (preview only)\n");
    let dependencies = dependencies::review(p, &mut text)?;
    let mut ok = !changed;
    let mut units = Vec::new();
    let mut proposals = Vec::new();
    for view in p.views(None)? {
        let sig = view.sig()?;
        let mut proposed = check::load_cases(&view)?;
        let mut ids = HashSet::new();
        ensure!(
            !proposed.is_empty() && proposed.iter().all(|r| ids.insert(r.id)),
            "need a nonempty recording with unique case IDs for {}",
            sig.name
        );
        let now = runner::run(
            &runners::original(&view)?,
            &sig,
            &check::as_cases(&proposed),
        )?;
        let mut changes = Vec::new();
        for row in &mut proposed {
            let new = now.get(&row.id).with_context(|| {
                format!("no upstream response for {} case {}", sig.name, row.id)
            })?;
            let same = match (&row.expect, new) {
                (Outcome::Ok(a), Outcome::Ok(b)) => wire::same(&sig.out_ty(), a, b),
                (old, new) => old == new,
            };
            if !same {
                changes.push(json!({"id":row.id,"args":row.args,"before":row.expect,"now":new}));
                row.expect = new.clone();
            }
        }
        let port = runners::port(&view, &PortRunner::Preview)?;
        let got = check::run_port(&view, &port, &sig, &proposed)?;
        let comparison = check::compare_all(&sig, p.manifest.level, &proposed, &got, "upstream");
        ok &= changes.is_empty() && comparison.passed() && comparison.skipped == 0;
        writeln!(
            text,
            "{}: {} of {} upstream outcomes changed, {} port mismatches, {} excluded, {} skipped.",
            sig.name,
            changes.len(),
            proposed.len(),
            comparison.mismatched,
            comparison.excluded,
            comparison.skipped
        )?;
        for detail in &comparison.details {
            writeln!(text, "{detail}")?;
        }
        let path = view.cases_path();
        ensure!(
            path.parent() == Some(p.state().as_path()),
            "invalid recording path"
        );
        let name = path
            .file_name()
            .context("missing recording name")?
            .to_owned();
        units.push(json!({"unit":sig.name,"recording":name.to_string_lossy(),"cases":proposed.len(),"changes":changes,
            "comparison":comparison,"examples":comparison.details}));
        proposals.push((name, proposed));
    }
    ensure!(
        evidence::fingerprint(p)? == fingerprint,
        "files changed while replaying upstream. Retry on a stable checkout"
    );
    if changed {
        writeln!(
            text,
            "The locked comparison changed. Review the original with contract check and contract review."
        )?;
    }
    let json = json!({"clean":ok,"reference_changed":changed,"fingerprint":fingerprint,
        "dependencies":dependencies,"units":units,"runner":"preview"});
    if let Some(dir) = output {
        fs::create_dir(dir).with_context(|| format!("creating {}", dir.display()))?;
        for (name, rows) in proposals {
            check::save_cases(&dir.join(name), &rows)?;
        }
        // Write the report last. An interrupted run has no complete summary.
        fs::write(
            dir.join("report.json"),
            serde_json::to_string_pretty(&json)?,
        )?;
        writeln!(
            text,
            "Proposed recordings in {}. Compare them with .rattle-anything/ before adopting changes.",
            dir.display()
        )?;
    }
    writeln!(
        text,
        "Only the user approves changes. Run the full gate with Rattle after review."
    )?;
    Ok(Report { ok, text, json })
}
