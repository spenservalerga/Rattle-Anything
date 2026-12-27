//! `status`: where a port stands, and the next step.

use crate::check::Report;
use crate::evidence::{self, Saved};
use crate::gate::{self, LockState};
use crate::project::{Level, Project};
use anyhow::Result;
use serde_json::{Value, json};
use std::fmt::Write as _;

/// One unit's state.
struct UnitState {
    name: String,
    cases: Option<usize>,
    /// The last diff of this unit.
    diff: Saved,
    /// Whether the port's function still has its `todo!()`.
    stub: bool,
    found: bool,
}

pub fn status(project: &Project) -> Result<Report> {
    let dir = project.dir.display().to_string();
    let level = project.manifest.level;
    let port = project
        .port_root()
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default();
    let fingerprint = evidence::fingerprint(project)?;
    let read = |name: &str| Saved::read(&project.state().join(name), &fingerprint);
    let mut units = Vec::new();
    for view in project.views(None)? {
        let sig = view.sig()?;
        let cases = std::fs::read_to_string(view.cases_path())
            .ok()
            .map(|t| t.lines().filter(|l| !l.trim().is_empty()).count());
        let (found, stub) = match crate::source::find_fn(&port, &sig.name) {
            Some(f) => (true, port[f.body_open..=f.body_close].contains("todo!(")),
            None => (false, false),
        };
        units.push(UnitState {
            diff: read(&format!("last-diff-{}.json", view.manifest.unit)),
            name: view.manifest.unit.clone(),
            cases,
            stub,
            found,
        });
    }
    let saved_gate = read("gate.json");
    let last_gate = saved_gate.current();
    let lock = gate::lock_state(project).ok();

    let mut text = format!(
        "Status of {dir}, {} unit{} at L{} {}: {}\n\n",
        units.len(),
        if units.len() == 1 { "" } else { "s" },
        level.number(),
        level.name(),
        level.claim(),
    );
    let width = units.iter().map(|u| u.name.len()).max().unwrap_or(4).max(4);
    let _ = writeln!(
        text,
        "  {:width$}  {:<11}  {:<8}  last diff",
        "unit", "recorded", "port"
    );
    for u in &units {
        let rec = match u.cases {
            Some(n) => format!("{n} cases"),
            None => "not yet".into(),
        };
        let port = match (u.found, u.stub) {
            (false, _) => "missing",
            (true, true) => "todo!()",
            (true, false) => "written",
        };
        let diff = match &u.diff {
            Saved::Current(d) => format!(
                "{}/{} match ({})",
                d["matched"],
                d["matched"].as_u64().unwrap_or(0) + d["mismatched"].as_u64().unwrap_or(0),
                d["runner"]
                    .as_str()
                    .unwrap_or("?")
                    .split(' ')
                    .next()
                    .unwrap_or("?")
            ),
            Saved::Stale => "stale".into(),
            Saved::Never => "none yet".into(),
        };
        let _ = writeln!(text, "  {:width$}  {rec:<11}  {port:<8}  {diff}", u.name);
    }
    text.push('\n');
    let lock_text = match &lock {
        Some(LockState::Matches) => {
            match crate::sign::check(project, crate::sign::signers(None).as_deref()) {
                Ok(s) if s.ok => format!("locked, unchanged. {}", s.text),
                Ok(s) => format!("NOT AGREED: {}", s.text),
                Err(e) => format!("locked, unchanged, but its signature can't be checked: {e:#}"),
            }
        }
        Some(LockState::Changed { .. }) => {
            "CHANGED since the lock: only the user relocks (`contract check` shows how)".into()
        }
        Some(LockState::Broken(why)) => format!("NOT VALID: {why}"),
        Some(LockState::Missing) if level > Level::Safe => {
            "not locked: the user reviews and locks it before the gate can pass".into()
        }
        Some(LockState::Missing) => "nothing to lock at L0".into(),
        None => "can't read the contract".into(),
    };
    let _ = writeln!(text, "contract    {lock_text}");
    match &saved_gate {
        Saved::Current(g) => {
            let failed: Vec<&str> = g["steps"]
                .as_array()
                .map(|s| {
                    s.iter()
                        .filter(|x| x["status"] == "fail")
                        .filter_map(|x| x["name"].as_str())
                        .collect()
                })
                .unwrap_or_default();
            let verdict = if g["passed"] == true {
                "passed".to_string()
            } else {
                format!("not passed (failing: {})", failed.join(", "))
            };
            let _ = writeln!(
                text,
                "last gate   {verdict} ({})",
                g["runner"].as_str().unwrap_or("?")
            );
        }
        Saved::Stale => text.push_str("last gate   stale (run the gate again)\n"),
        Saved::Never => text.push_str("last gate   not run yet\n"),
    }

    // The next step: the first thing that is missing, in the loop's order.
    let multi = units.len() > 1;
    let unit_flag = |u: &UnitState| {
        if multi {
            format!(" --unit {}", u.name)
        } else {
            String::new()
        }
    };
    let next = if let Some(u) = units.iter().find(|u| u.cases.is_none()) {
        format!(
            "record the original: rattle-anything record {dir}{}",
            unit_flag(u)
        )
    } else if let Some(u) = units.iter().find(|u| u.stub || !u.found) {
        format!(
            "write the port of `{}` in {}, then: rattle-anything diff {dir}{} --runner preview",
            u.name,
            project
                .port_root()
                .map(|p| crate::project::relative_to(&p, &project.dir))
                .unwrap_or_else(|_| "src/".into()),
            unit_flag(u)
        )
    } else if let Some(u) = units
        .iter()
        .find(|u| u.diff.current().is_none_or(|d| d["passed"] != true))
    {
        let verb = if u.diff.current().is_none() {
            "compare"
        } else {
            "make the port match"
        };
        format!(
            "{verb}: rattle-anything diff {dir}{} --runner preview",
            unit_flag(u)
        )
    } else if level > Level::Safe && matches!(lock, Some(LockState::Missing | LockState::Broken(_)))
    {
        format!(
            "the user reviews the contract and locks it: rattle-anything contract review {dir}, then contract lock"
        )
    } else if matches!(lock, Some(LockState::Changed { .. })) {
        format!("review what changed: rattle-anything contract check {dir}")
    } else if last_gate.is_some_and(|g| g["passed"] == true) {
        "done: the gate passed. Climb a level with `rattle-anything level`, or port the next function"
            .into()
    } else if last_gate.is_some_and(|g| {
        g["runner"] != "rattle"
            && g["steps"].as_array().is_some_and(|s| {
                s.iter().all(|x| {
                    x["status"] != "fail"
                        || x["name"]
                            .as_str()
                            .is_some_and(|n| gate::NEEDS_RATTLE.contains(&n))
                })
            })
    }) {
        format!(
            "every behavior check passes; only Rattle's toolchain checks the proofs: rattle-anything gate {dir} --runner rattle (`rattle-anything doctor` says what it needs)"
        )
    } else {
        format!("run the gate: rattle-anything gate {dir}")
    };
    let _ = writeln!(text, "\nnext        {next}");

    let json_units: Vec<Value> = units
        .iter()
        .map(|u| json!({"unit": u.name, "cases": u.cases, "port_written": u.found && !u.stub, "last_diff": u.diff.current(), "diff_stale": matches!(u.diff, Saved::Stale)}))
        .collect();
    Ok(Report {
        ok: true,
        json: json!({
            "dir": dir, "level": level.name(), "units": json_units,
            "contract": lock_text, "last_gate": last_gate, "gate_stale": matches!(saved_gate, Saved::Stale), "next": next,
        }),
        text,
    })
}
