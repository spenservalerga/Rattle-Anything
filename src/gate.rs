//! The contract lock and the gate.
//!
//! A port is done when it matches the original on recorded and held-out inputs, reaches its
//! level, has no lint errors, Rattle's build checks every proof, and the contract that those
//! proofs prove is the one the user reviewed. The lock exists because the cheapest way to make a
//! proof pass is to prove something weaker.

use crate::check::{self, Report};
use crate::lint::{self, Severity};
use crate::project::{Level, Lock, Project};
use crate::runners::{self, PortRunner};
use crate::source;
use anyhow::{Context, Result, bail};
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fmt::Write;
use std::process::Command;

/// The text that a contract's meaning depends on: the function's marks, header and clauses, the
/// crate's inner attributes, and the specs (comments and blank lines left out).
pub fn contract_snapshot(project: &Project) -> Result<String> {
    let root = project.port_root()?;
    let src = std::fs::read_to_string(&root)?;
    let mut s = String::new();
    for a in source::inner_attrs(&src) {
        let _ = writeln!(s, "{a}");
    }
    for (i, u) in project.all_units().iter().enumerate() {
        let unit = &u.unit;
        let f = source::find_fn(&src, unit)
            .with_context(|| format!("no `fn {unit}` in {}", root.display()))?;
        if i > 0 {
            s.push('\n');
        }
        s.push_str(&source::contract_text(&src, &f));
    }
    let specs = project.dir.join("specs");
    for file in lint::files_under(&specs) {
        if file.extension().is_none_or(|e| e != "antt") {
            continue;
        }
        let text = std::fs::read_to_string(&file)?;
        let _ = writeln!(
            s,
            "\n-- {}",
            file.strip_prefix(&project.dir).unwrap_or(&file).display()
        );
        for line in text.lines() {
            let t = line.trim_end();
            if t.trim().is_empty() || t.trim_start().starts_with("--") {
                continue;
            }
            let _ = writeln!(s, "{t}");
        }
    }
    Ok(s)
}

/// The snapshot as a person reviews it: AnTT import blocks folded to one line. The hash still
/// covers them, since an import can change what a name in the contract means.
pub fn review_view(snap: &str) -> String {
    let mut out = String::new();
    let mut folded = 0usize;
    let mut in_import = false;
    let flush = |out: &mut String, folded: &mut usize| {
        if *folded > 0 {
            let _ = writeln!(out, "-- ({} import lines)", *folded);
            *folded = 0;
        }
    };
    for line in snap.lines() {
        let t = line.trim_start();
        let continuation = in_import && line.starts_with(' ') && !t.is_empty();
        if t.starts_with("from ") || t.starts_with("use ") || continuation {
            in_import = true;
            folded += 1;
            continue;
        }
        in_import = false;
        flush(&mut out, &mut folded);
        out.push_str(line);
        out.push('\n');
    }
    flush(&mut out, &mut folded);
    out
}

pub fn hash(text: &str) -> String {
    let d = Sha256::digest(text.as_bytes());
    d.iter().map(|b| format!("{b:02x}")).collect()
}

pub enum LockState {
    Missing,
    Matches,
    Changed { locked: String, now: String },
}

pub fn lock_state(project: &Project) -> Result<LockState> {
    let Some(lock) = &project.manifest.lock else {
        return Ok(LockState::Missing);
    };
    let now = contract_snapshot(project)?;
    Ok(if hash(&now) == lock.hash {
        LockState::Matches
    } else {
        LockState::Changed {
            locked: lock.contract.clone(),
            now,
        }
    })
}

pub fn show(project: &Project) -> Result<Report> {
    let snap = contract_snapshot(project)?;
    let state = lock_state(project)?;
    let status = match &state {
        LockState::Missing => "not locked".to_string(),
        LockState::Matches => "locked, unchanged".to_string(),
        LockState::Changed { .. } => "CHANGED since it was locked".to_string(),
    };
    let names: Vec<String> = project
        .all_units()
        .iter()
        .map(|u| format!("`{}`", u.unit))
        .collect();
    let mut text = format!(
        "Contract of {} ({status}):\n\n{}",
        names.join(", "),
        review_view(&snap)
    );
    if let LockState::Changed { locked, now } = &state {
        text.push_str("\nChanges since the lock:\n");
        text.push_str(&line_diff(locked, now));
    }
    Ok(Report {
        ok: !matches!(state, LockState::Changed { .. }),
        json: json!({"contract": snap, "status": status}),
        text,
    })
}

/// How many recorded inputs each unit may leave out, as the lock says.
fn excluded_text(project: &Project, lock: &Lock) -> String {
    if !project.is_multi() {
        return lock.accepted_excluded.to_string();
    }
    let mut parts = Vec::new();
    for u in project.all_units() {
        let n = if u.unit == project.manifest.unit {
            lock.accepted_excluded
        } else {
            lock.accepted_units.get(&u.unit).copied().unwrap_or(0)
        };
        parts.push(format!("{n} (`{}`)", u.unit));
    }
    parts.join(", ")
}

/// Locks the contract. `accept_excluded` is for `unit`, or the first unit when none is named.
pub fn lock(
    project: &mut Project,
    accept_excluded: Option<usize>,
    unit: Option<&str>,
    axioms: Vec<String>,
) -> Result<Report> {
    let undefined = crate::lint::undefined_specs(&project.dir)?;
    if let Some(f) = undefined.first() {
        bail!(
            "not locked: {}:{}: {}. A contract that names a spec nobody wrote says nothing yet: \
             write the specs, then lock",
            f.file,
            f.line,
            f.message
        );
    }
    let snap = contract_snapshot(project)?;
    let previous = project.manifest.lock.clone();
    let first = project.manifest.unit.clone();
    let target = unit.unwrap_or(&first).to_string();
    project.views(Some(&target))?;
    let mut accepted_units = previous
        .as_ref()
        .map(|l| l.accepted_units.clone())
        .unwrap_or_default();
    let mut accepted_first = previous.as_ref().map(|l| l.accepted_excluded).unwrap_or(0);
    if let Some(n) = accept_excluded {
        if target == first {
            accepted_first = n;
        } else {
            accepted_units.insert(target.clone(), n);
        }
    }
    let lock = Lock {
        hash: hash(&snap),
        contract: snap.clone(),
        accepted_excluded: accepted_first,
        axioms: if axioms.is_empty() {
            previous.map(|l| l.axioms).unwrap_or_default()
        } else {
            axioms
        },
        accepted_units,
    };
    let text = format!(
        "Locked the contract of {}. The gate now refuses any change to it or to the specs.\n\
         Inputs that the port may leave out: {}. Axioms allowed: {}.\n\n{}\n\
         Locking is the user's decision: read the contract above and the specs it names, and ask\n\
         what a lazy or wrong program could return and still meet it.\n",
        project
            .all_units()
            .iter()
            .map(|u| format!("`{}`", u.unit))
            .collect::<Vec<_>>()
            .join(", "),
        excluded_text(project, &lock),
        if lock.axioms.is_empty() {
            "none".to_string()
        } else {
            lock.axioms.join(", ")
        },
        review_view(&snap)
    );
    project.manifest.lock = Some(lock);
    project.save()?;
    Ok(Report {
        ok: true,
        json: json!({"hash": project.manifest.lock.as_ref().unwrap().hash}),
        text,
    })
}

fn line_diff(old: &str, new: &str) -> String {
    let o: Vec<&str> = old.lines().collect();
    let n: Vec<&str> = new.lines().collect();
    let mut s = String::new();
    for l in &o {
        if !n.contains(l) {
            let _ = writeln!(s, "- {l}");
        }
    }
    for l in &n {
        if !o.contains(l) {
            let _ = writeln!(s, "+ {l}");
        }
    }
    s
}

/// The highest rung that every unit's function reaches, from the port's file and marks.
pub fn level_reached(project: &Project) -> Result<(Level, String)> {
    let units = project.all_units();
    let mut lowest: Option<(Level, String)> = None;
    for u in &units {
        let (l, why) = unit_level(project, &u.unit)?;
        let why = if units.len() > 1 {
            format!("`{}`: {why}", u.unit)
        } else {
            why
        };
        if lowest.as_ref().is_none_or(|(m, _)| l < *m) {
            lowest = Some((l, why));
        }
    }
    Ok(lowest.expect("a project has a unit"))
}

fn unit_level(project: &Project, unit: &str) -> Result<(Level, String)> {
    let root = project.port_root()?;
    let src = std::fs::read_to_string(&root)?;
    let inner = source::inner_attrs(&src);
    let is_rs = root.extension().is_some_and(|e| e == "rs");
    if is_rs || inner.iter().any(|a| a.contains("dialect(Rust)")) {
        return Ok((Level::Safe, "the port is in the Rust dialect".into()));
    }
    let f = source::find_fn(&src, unit)
        .with_context(|| format!("no `fn {unit}` in {}", root.display()))?;
    let crate_total = inner.iter().any(|a| a == "#![total]");
    let total = (f.has_attr("total") || crate_total) && !f.has_attr("partial");
    let never =
        total || f.has_attr("never_panics") || inner.iter().any(|a| a == "#![never_panics]");
    let weakened = f
        .clauses
        .iter()
        .any(|c| c.keyword == "panics_only_if" && c.body.trim() != "⊥")
        || f.clauses
            .iter()
            .any(|c| c.keyword == "total_if" && c.body.trim() != "⊤");
    let ensures = f.clauses.iter().any(|c| c.keyword == "ensures");
    Ok(if weakened {
        (
            Level::Safe,
            "a `panics_only_if` or `total_if` clause weakens the function's mark".into(),
        )
    } else if total && ensures {
        (Level::Correct, "#[total] with an ensures clause".into())
    } else if total {
        (Level::Total, "#[total], no ensures clause".into())
    } else if never {
        (Level::PanicFree, "#[never_panics]".into())
    } else {
        (Level::Safe, "plain Rattle with no mark".into())
    })
}

#[derive(Serialize)]
struct Step {
    name: &'static str,
    status: &'static str,
    detail: String,
}

pub struct GateArgs {
    pub runner: PortRunner,
    pub held_out: usize,
    pub accept_excluded: Option<usize>,
}

pub fn gate(project: &Project, args: &GateArgs) -> Result<Report> {
    let mut steps: Vec<Step> = Vec::new();
    let level = project.manifest.level;
    let mut push = |name, ok: bool, detail: String| {
        steps.push(Step {
            name,
            status: if ok { "pass" } else { "fail" },
            detail,
        });
    };

    // 1. Level
    let (reached, why) = level_reached(project)?;
    push(
        "level",
        reached >= level,
        format!("claims {level}, the source reaches {reached} ({why})"),
    );

    // 2. Lint
    let findings = lint::lint_project(project)?;
    let errors: Vec<_> = findings
        .iter()
        .filter(|f| f.severity == Severity::Error)
        .collect();
    push(
        "lint",
        errors.is_empty(),
        if errors.is_empty() {
            "no Rattle traps that the gate refuses".into()
        } else {
            errors
                .iter()
                .map(|f| format!("{} {}:{} {}", f.rule, f.file, f.line, f.message))
                .collect::<Vec<_>>()
                .join("; ")
        },
    );

    // 3. Contract lock
    match lock_state(project)? {
        LockState::Matches => push("contract", true, "unchanged since the user locked it".into()),
        LockState::Missing if level == Level::Correct => push(
            "contract",
            false,
            "not locked: a functional contract needs the user's review (`rattle-anything contract lock`)".into(),
        ),
        LockState::Missing => push("contract", true, "no functional contract at this level; nothing to lock".into()),
        LockState::Changed { locked, now } => push(
            "contract",
            false,
            format!("changed since it was locked; only the user relocks.\n{}", line_diff(&locked, &now)),
        ),
    }

    // 4-6. Recorded cases, the domain and held-out inputs, for each unit.
    let views = project.views(None)?;
    let multi = views.len() > 1;
    let mut rec = (true, Vec::new());
    let mut dom = (true, Vec::new());
    let mut held = (true, Vec::new());
    let mut shell = (true, Vec::new());
    for v in &views {
        let name = |t: String| {
            if multi {
                format!("`{}`: {t}", v.manifest.unit)
            } else {
                t
            }
        };
        let sig = v.sig()?;
        let recs = check::load_cases(v)?;
        let port = runners::port(v, &args.runner)?;
        let cases: Vec<_> = recs
            .iter()
            .map(|r| crate::runner::Case {
                id: r.id,
                args: &r.args,
            })
            .collect();
        let got = crate::runner::run(&port, &sig, &cases)?;
        let c = check::compare_all(&sig, level, &recs, &got, "recorded");
        rec.0 &= c.passed();
        rec.1.push(name(format!(
            "{}/{} match{}",
            c.matched,
            c.matched + c.mismatched,
            if c.details.is_empty() {
                String::new()
            } else {
                format!("\n{}", c.details.join("\n"))
            }
        )));

        let accepted = if v.sel == 0 {
            args.accept_excluded
                .unwrap_or_else(|| v.accepted_excluded())
        } else {
            v.accepted_excluded()
        };
        dom.0 &= c.excluded == accepted;
        dom.1.push(name(if c.excluded == 0 {
            "every recorded input is in the port's domain".into()
        } else if c.excluded == accepted {
            format!(
                "{accepted} recorded inputs where the original fails or overflows are left out of the port's domain, as the user accepted"
            )
        } else {
            let unit_flag = if multi {
                format!(" --unit {}", v.manifest.unit)
            } else {
                String::new()
            };
            format!(
                "{} recorded inputs where the original fails or overflows are left out of the port's domain; the user accepted {accepted}. Review them, then `contract lock --accept-excluded {}{unit_flag}`",
                c.excluded, c.excluded
            )
        }));

        if v.is_program() {
            match check::shell_check(v, &args.runner)? {
                Some(s) => {
                    shell.0 &= s.passed();
                    shell.1.push(name(format!(
                        "the built program (shell/src/{}.rs) matches {}/{} recorded cases end to end. \
                         It reads and prints with std's IO, which has no proofs, so only what it calls is proved{}",
                        v.manifest.unit,
                        s.matched,
                        s.matched + s.mismatched,
                        if s.details.is_empty() {
                            String::new()
                        } else {
                            format!("\n{}", s.details.join("\n"))
                        }
                    )));
                }
                None => {
                    shell.0 = false;
                    shell.1.push(name(format!(
                        "not run: the runner is {}, which serves only the function",
                        args.runner.label()
                    )));
                }
            }
        }

        let (h, n) = check::held_out(v, &port, args.held_out)?;
        // With few possible inputs, the recording may hold them all, leaving none to hold out.
        let every = v.sig()?.input_count();
        if n == 0 && every.is_some() && Some(check::recorded_inputs(v)? as u128) == every {
            held.1.push(name(format!(
                "nothing to hold out: the recording has all {} inputs the signature allows",
                every.unwrap_or(0)
            )));
            continue;
        }
        held.0 &= h.mismatched == 0 && n > 0;
        held.1.push(name(format!(
            "{}/{} fresh and perturbed inputs match{}",
            h.matched,
            h.matched + h.mismatched,
            if h.details.is_empty() {
                String::new()
            } else {
                format!("\n{}", h.details.join("\n"))
            }
        )));
    }
    push("recorded", rec.0, rec.1.join("\n"));
    if !shell.1.is_empty() {
        push("program", shell.0, shell.1.join("\n"));
    }
    push("domain", dom.0, dom.1.join("\n"));
    push("held-out", held.0, held.1.join("\n"));

    // 7. Proofs
    let proofs = match &args.runner {
        PortRunner::Rattle => {
            let out = Command::new("bazel")
                .args(["build", "//:port"])
                .current_dir(&project.dir)
                .output()
                .context("running bazel")?;
            let log = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            let axioms: Vec<&str> = log
                .lines()
                .filter(|l| l.to_lowercase().contains("axiom"))
                .collect();
            let ok = out.status.success();
            let detail = if ok {
                if axioms.is_empty() {
                    "`bazel build //:port` checked every proof, with no axioms".to_string()
                } else {
                    format!(
                        "`bazel build //:port` passed, assuming:\n{}",
                        axioms.join("\n")
                    )
                }
            } else {
                let goals: Vec<&str> = log
                    .lines()
                    .filter(|l| l.starts_with("error") || l.trim_start().starts_with("goal"))
                    .take(20)
                    .collect();
                format!(
                    "`bazel build //:port` failed:\n{}",
                    if goals.is_empty() {
                        crate::runner::tail(&log, 30)
                    } else {
                        goals.join("\n")
                    }
                )
            };
            Some((ok, detail))
        }
        other => {
            push(
                "proofs",
                false,
                format!(
                    "not checked: the runner is {}. Only Rattle's own build (`--runner rattle`) checks proofs",
                    other.label()
                ),
            );
            None
        }
    };
    if let Some((ok, detail)) = proofs {
        push("proofs", ok, detail);
    }

    let passed = steps.iter().all(|s| s.status == "pass");
    let mut text = String::new();
    let names: Vec<String> = project
        .all_units()
        .iter()
        .map(|u| format!("`{}`", u.unit))
        .collect();
    let _ = writeln!(
        text,
        "Gate for {} at {level}: {}\n",
        names.join(", "),
        level.claim()
    );
    for s in &steps {
        let mark = if s.status == "pass" { "pass" } else { "FAIL" };
        let mut lines = s.detail.lines();
        let _ = writeln!(text, "{mark}  {:<9} {}", s.name, lines.next().unwrap_or(""));
        for l in lines {
            let _ = writeln!(text, "                {l}");
        }
    }
    let behavior_ok = steps
        .iter()
        .filter(|s| s.name != "proofs")
        .all(|s| s.status == "pass");
    if passed {
        let _ = writeln!(
            text,
            "\nGate passed. Rattle checked that the port meets its locked contract, and it matched the original on every input tried."
        );
    } else if behavior_ok && args.runner != PortRunner::Rattle {
        let _ = writeln!(
            text,
            "\nNot passed: every behavior check passes, but no proof was checked. Run the gate with Rattle's toolchain (`--runner rattle`)."
        );
    } else {
        let _ = writeln!(text, "\nGate not passed.");
    }
    let units: Vec<String> = project.all_units().into_iter().map(|u| u.unit).collect();
    let json = json!({"unit": project.manifest.unit, "units": units, "level": level.name(), "passed": passed, "runner": args.runner.label(), "steps": steps});
    std::fs::create_dir_all(project.state())?;
    std::fs::write(
        project.state().join("gate.json"),
        serde_json::to_string_pretty(&json)?,
    )?;
    Ok(Report {
        text,
        ok: passed,
        json,
    })
}

/// Climb one rung: change the claimed level and say what the port now owes.
pub fn set_level(project: &mut Project, to: Level) -> Result<Report> {
    let from = project.manifest.level;
    if to == from {
        bail!("the unit already aims for {to}");
    }
    project.manifest.level = to;
    project.save()?;
    let names: Vec<String> = project
        .all_units()
        .iter()
        .map(|u| format!("`{}`", u.unit))
        .collect();
    let verb = if names.len() > 1 { "aim" } else { "aims" };
    let mut text = format!(
        "{} now {verb} for {to}: {}.\n",
        names.join(", "),
        to.claim()
    );
    if to > Level::Safe {
        crate::scaffold::write_proof_files(project, &project.sig()?)?;
        text.push_str("Wrote any missing specs/ and proofs/ files, and refreshed TASK.md.\n");
    }
    if from == Level::Safe && to > Level::Safe {
        text.push_str(
            "\nRename src/lib.rs to src/lib.rt and add #![targets(\"x86_64-linux\")] at its top.\n",
        );
    }
    match to {
        Level::PanicFree => text.push_str("Mark each function #[never_panics]. Every `+`, `[i]` and `as` is now a goal.\n"),
        Level::Total => text.push_str("Mark each function #[total]. Every `while`/`loop` needs a measure in proofs/Invariants.antt.\n"),
        Level::Correct => text.push_str("Add `ensures { result ≡ specs.NAME .. }`, define the spec in specs/Lib.antt, and have the user lock it.\n"),
        Level::Safe => {}
    }
    Ok(Report {
        text,
        ok: true,
        json: json!({"from": from.name(), "to": to.name()}),
    })
}
