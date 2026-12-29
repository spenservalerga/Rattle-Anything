//! `trust`: one page on what a port's proofs rest on.
//!
//! "Proved" says little without what it is proved from. This lists what Rattle checked, what only
//! tests did, what a person accepted, and what is taken on trust, for this port as it is now.

use crate::check::{Comparison, Report};
use crate::evidence::{self, Saved};
use crate::gate::{self, LockState};
use crate::project::{Level, Project};
use crate::{sign, source};
use anyhow::Result;
use serde::Deserialize;
use serde_json::{Value, json};
use std::fmt::Write;
use std::path::Path;

/// What `stress` last found, a line for each function, and whether it found nothing wrong.
fn stressed(fingerprint: &str, views: &[Project]) -> (Vec<String>, Vec<Value>) {
    let mut lines = Vec::new();
    let mut results = Vec::new();
    for v in views {
        let name = &v.manifest.unit;
        let r = match Saved::read(&crate::stress::last(v), fingerprint) {
            Saved::Current(r) => r,
            Saved::Stale => {
                lines.push(format!(
                    "`{name}`: not tried since the port or its contract last changed."
                ));
                continue;
            }
            Saved::Never => {
                lines.push(format!("`{name}`: not tried here."));
                continue;
            }
        };
        let compared = r["compared"].as_u64().unwrap_or(0);
        let apart = r["differences"].as_array().map_or(0, |d| d.len());
        let builds = if r["rustc_built"] == json!(false) {
            "rustc can't build it, so there was nothing to compare".to_string()
        } else if apart > 0 {
            "**the two compilers' builds differ** on some inputs".to_string()
        } else {
            format!("Rattle's build and rustc's agreed on {compared} inputs")
        };
        let stack = &r["stack"];
        let g = &stack["grows"];
        let stack = if let Some(param) = g["param"].as_str() {
            let died = if g["seen"] == json!(true) {
                "it ran"
            } else {
                "it would run"
            };
            format!(
                "**{died} out of stack with about {} {} in `{param}`**",
                crate::stress::about(g["runs_out_at"].as_u64().unwrap_or(0)),
                g["unit"].as_str().unwrap_or("items")
            )
        } else if let Some(why) = stack["not_measured"].as_str() {
            format!("its stack wasn't measured: {why}")
        } else {
            "its stack didn't grow with its arguments".to_string()
        };
        lines.push(format!("`{name}`: {builds}, and {stack}."));
        results.push(r);
    }
    (lines, results)
}

pub fn trust(project: &Project, signers: Option<&Path>) -> Result<Report> {
    let level = project.manifest.level;
    let views = project.views(None)?;
    let fingerprint = evidence::fingerprint(project)?;
    let seen = Saved::read(&project.state().join("gate.json"), &fingerprint);
    let gate = seen.current();
    let comparisons = gate.and_then(|g| g.get("comparisons"));
    let proved = gate
        .and_then(|g| g["steps"].as_array())
        .is_some_and(|steps| {
            steps
                .iter()
                .any(|s| s["name"] == "proofs" && s["status"] == "pass")
        });
    let passed = gate.is_some_and(|g| g["passed"] == true);

    let names: Vec<String> = views
        .iter()
        .map(|v| format!("`{}`", v.manifest.unit))
        .collect();
    let mut text = format!("# What you trust: {}\n\n", names.join(", "));
    let verdict = match &seen {
        Saved::Never => {
            "**Nothing here was checked on this machine yet.** Run `rattle-anything gate --runner rattle`, then this again."
        }
        Saved::Stale => {
            "**The last gate result is stale.** The files changed or the report predates content checks. Run `rattle-anything gate --runner rattle` again."
        }
        Saved::Current(_) if passed => {
            "**The last gate on this machine passed,** and the checked files still match. That is what `.rattle-anything/gate.json` says, which \
             anyone who can write here can edit, so run the gate yourself where it matters."
        }
        Saved::Current(_) if proved => {
            "**Rattle checked the proofs, but the gate didn't pass.** `rattle-anything status` says what failed."
        }
        Saved::Current(_) => {
            "**The proofs aren't checked.** Only a gate with `--runner rattle` does that."
        }
    };
    let _ = writeln!(text, "{verdict}\n");

    // What is proved, or would be.
    let _ = writeln!(
        text,
        "## {}\n\nFor every input that its `requires` allows, at {level}: {}.\n",
        if proved {
            "What Rattle proved"
        } else {
            "What the proofs are to show"
        },
        level.claim()
    );
    let src = std::fs::read_to_string(project.port_root()?)?;
    for v in &views {
        let sig = v.sig()?;
        for g in sig.functions() {
            let f = source::find_unit(&src, &g.name)?;
            let _ = writeln!(text, "- `{g}`");
            for c in &f.clauses {
                let notation = source::collapse(&src[c.start..c.end]);
                let _ = match source::words_above(&src, c.start, "//") {
                    Some(w) => writeln!(
                        text,
                        "  - {}{}",
                        if c.keyword == "requires" {
                            "Only if: "
                        } else {
                            ""
                        },
                        w.replace("\n\n", " ")
                    ),
                    None => writeln!(text, "  - `{notation}`"),
                };
            }
        }
        if level < Level::Correct {
            text.push_str("  - Not that its answers are right. Only L3 has Rattle prove that.\n");
        }
        if v.is_program() {
            let how = crate::shell::proof(v);
            if !matches!(how, crate::shell::Proof::None(_)) {
                let shape = crate::program::Shape::of(&v.sig()?);
                let _ = writeln!(text, "  - {}.", crate::shell::means(&how, shape));
            }
        }
    }

    text.push_str("\n## What only tests show\n\n");
    for v in &views {
        let name = &v.manifest.unit;
        if let Some(result) = comparisons.and_then(|c| c.get(name)) {
            let recorded = Comparison::deserialize(&result["recorded"])?;
            let held = Comparison::deserialize(&result["held_out"])?;
            let _ = writeln!(
                text,
                "- `{name}`: {}. {}.",
                recorded.line("recorded inputs "),
                if result["distinct_held_out"] == 0 {
                    "No held-out inputs tried".into()
                } else {
                    held.line("distinct held-out inputs ")
                }
            );
            if let Some(n) = result["stale_answers"].as_u64().filter(|n| *n > 0) {
                let _ = writeln!(text, "  - {n} recorded answers disagree with the original.");
            }
        } else {
            let _ = writeln!(
                text,
                "- `{name}`: no current gate results for comparison with the original."
            );
        }
        for g in v.sig()?.functions() {
            if let Some(note) = g.stand_in_note() {
                let _ = writeln!(text, "  - `{}` is generic: {note}.", g.name);
            }
        }
        if v.is_program()
            && let crate::shell::Proof::None(why) = crate::shell::proof(v)
        {
            let _ = writeln!(
                text,
                "- That the program around `{name}` reads and prints right. It isn't proved: {why}."
            );
        }
    }
    text.push_str(
        "- These comparisons sample the original. `rattle-anything bugs` looks for where it goes wrong.\n",
    );

    text.push_str("\n## What a person agreed to\n\n");
    let state = gate::lock_state(project)?;
    let mut agreed = false;
    match &state {
        LockState::Matches => {
            let s = sign::check(project, signers)?;
            agreed = s.ok;
            let _ = writeln!(text, "- The contract: locked and unchanged. {}.", s.text);
        }
        LockState::Missing => text.push_str("- **Nothing: the contract isn't locked.**\n"),
        LockState::Changed { .. } => {
            text.push_str("- **An older contract.** This one changed since it was locked.\n")
        }
        LockState::Broken(why) => {
            let _ = writeln!(
                text,
                "- **Nothing that counts:** the lock isn't valid, since {why}."
            );
        }
    }
    let untracked = crate::dependencies::untracked(project)?;
    if !untracked.is_empty() {
        let _ = writeln!(
            text,
            "- **Not covered by any lock:** {}, which the original uses or is built with. `contract track DIR --auto` selects such files.",
            crate::dependencies::named(&untracked)
        );
    }
    let mut axioms = Vec::new();
    if let Some(lock) = &project.manifest.lock {
        for v in &views {
            for (n, what) in [
                (v.accepted_excluded(), "gives no answer"),
                (v.accepted_refused(), "does answer"),
            ] {
                if n > 0 {
                    let _ = writeln!(
                        text,
                        "- `{}` may leave out {n} recorded inputs where the original {what}.",
                        v.manifest.unit
                    );
                }
            }
        }
        axioms = lock.axioms.clone();
    }
    let _ = writeln!(
        text,
        "- Axioms, which are assumed without proof: {}.",
        if axioms.is_empty() {
            "none".to_string()
        } else {
            axioms.join(", ")
        }
    );

    text.push_str(
        "\n## What is taken on trust\n\n\
         This is the same for every port, and is from Rattle's own threat model, `rattle/docs/THREAT_MODEL.md` in its\n\
         repository:\n\n\
         - AnTT, which checks the proofs, and Rattle's front end, which turns the source into what they are about. A\n  \
           mistake there can prove the wrong program.\n\
         - The definitions and contracts of Rattle's own library, and its models of the processor and of Linux.\n\
         - Bazel, and the machine that ran the build.\n",
    );
    text.push_str(
        "\n## What nothing here promises\n\n\
         - That it never runs out of stack or memory, which ends the program. `rattle-anything stress` measures the\n  \
           stack, and compares Rattle's compiler with rustc.\n\
         - How long it takes, how much memory it uses, or that it leaks no secrets by its timing.\n\
         - Anything about code around the port. It is a library, and some of Rattle's checks run only on a whole\n  \
           program, so rely on its contract from a program that Rattle verified.\n",
    );
    let (tried, stress) = stressed(&fingerprint, &views);
    if !stress.is_empty() || views.len() == 1 {
        text.push_str("- What `stress` last found, which is a test and no proof:\n");
        for l in &tried {
            let _ = writeln!(text, "  - {l}");
        }
    }
    if level < Level::Total {
        text.push_str("- That it ever returns, below L2.\n");
    }
    if level == Level::Safe {
        text.push_str("- That it doesn't panic, at L0.\n");
    }

    Ok(Report {
        // With keys to trust, a contract that none of them signed isn't one to rely on.
        ok: signers.is_none() || agreed,
        json: json!({
            "units": views.iter().map(|v| v.manifest.unit.clone()).collect::<Vec<_>>(),
            "level": level.name(), "gate_current": matches!(seen, Saved::Current(_)),
            "comparisons": comparisons, "proved": proved, "gate_passed": passed, "axioms": axioms, "stress": stress,
            "locked": matches!(state, LockState::Matches), "agreed": agreed,
        }),
        text,
    })
}
