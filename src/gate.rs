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
use std::path::{Path, PathBuf};

/// The text that a contract's meaning depends on, without comments and blank lines: the crate's
/// inner attributes, each unit's marks, header and clauses, the types, constants and imports
/// that those or the specs name, and the files of `specs/` and `lemmas/` (which specs can
/// import, so Rattle's threat model has them reviewed too).
pub fn contract_snapshot(project: &Project) -> Result<String> {
    let root = project.port_root()?;
    let src = std::fs::read_to_string(&root)?;
    let mut s = String::new();
    for a in source::inner_attrs(&src) {
        let _ = writeln!(s, "{a}");
    }
    for (i, g) in project.functions()?.iter().enumerate() {
        let f = source::find_unit(&src, &g.name).with_context(|| root.display().to_string())?;
        if i > 0 {
            s.push('\n');
        }
        s.push_str(&source::contract_text(&src, &f));
    }
    let antt = spec_text(project)?;
    let items = contract_items(project, &[&s, &antt])?;
    for (name, items) in &items {
        let _ = writeln!(
            s,
            "\n-- {name}: types, constants and imports the contract depends on"
        );
        for item in items {
            let _ = writeln!(s, "{item}");
        }
    }
    s.push_str(&antt);
    Ok(s)
}

/// The files of `specs/` and `lemmas/`, without comments and blank lines.
fn spec_text(project: &Project) -> Result<String> {
    let mut antt = String::new();
    for sub in ["specs", "lemmas"] {
        for file in lint::files_under(&project.dir.join(sub)) {
            if file.extension().is_none_or(|e| e != "antt") {
                continue;
            }
            let text = std::fs::read_to_string(&file)?;
            let _ = writeln!(
                antt,
                "\n-- {}",
                file.strip_prefix(&project.dir).unwrap_or(&file).display()
            );
            for line in text.lines() {
                let t = line.trim_end();
                if t.trim().is_empty() || t.trim_start().starts_with("--") {
                    continue;
                }
                let _ = writeln!(antt, "{t}");
            }
        }
    }
    Ok(antt)
}

/// What `texts`, the clauses and specs, name in the port's own code, by file: `types.LIMIT` is only
/// as good as `LIMIT`. A second pass takes what one file's items name in another.
pub fn contract_items(project: &Project, texts: &[&str]) -> Result<Vec<(String, Vec<String>)>> {
    let mut known = std::collections::HashSet::new();
    for t in texts {
        known.extend(source::words(t));
    }
    let files: Vec<(String, String)> = lint::files_under(&project.dir.join("src"))
        .into_iter()
        .filter(|p| p.extension().is_some_and(|e| e == "rt" || e == "rs"))
        .map(|p| {
            let name = p.strip_prefix(&project.dir).unwrap_or(&p).display();
            Ok((name.to_string(), std::fs::read_to_string(&p)?))
        })
        .collect::<Result<_>>()?;
    loop {
        let before = known.len();
        for (_, text) in &files {
            source::contract_items(text, &mut known);
        }
        if known.len() == before {
            break;
        }
    }
    Ok(files
        .into_iter()
        .map(|(name, text)| {
            let items = source::contract_items(&text, &mut known);
            (name, items)
        })
        .filter(|(_, items)| !items.is_empty())
        .collect())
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

/// A file's hash, with line endings as git keeps them, so a checkout elsewhere agrees.
fn file_hash(path: &Path) -> String {
    match std::fs::read(path) {
        Ok(bytes) => {
            let mut d = Sha256::new();
            for part in bytes.split_inclusive(|b| *b == b'\n') {
                match part.strip_suffix(b"\r\n") {
                    Some(line) => {
                        d.update(line);
                        d.update(b"\n");
                    }
                    None => d.update(part),
                }
            }
            d.finalize().iter().map(|b| format!("{b:02x}")).collect()
        }
        Err(_) => "missing".into(),
    }
}

/// What each unit is compared with: its signature, and the original's function, command and
/// file. A port that matches some other original says nothing about this one. Files go by name
/// and content, not by folder, so moving a project changes nothing.
pub fn reference(project: &Project) -> Result<String> {
    comparison(project, false)
}

fn comparison(project: &Project, locking: bool) -> Result<String> {
    let mut s = String::new();
    for (i, u) in project.all_units().iter().enumerate() {
        let o = &u.original;
        let _ = writeln!(s, "{}", u.signature);
        for t in &u.types {
            let _ = writeln!(s, "  type: {t}");
        }
        let _ = writeln!(s, "  original: {} `{}`", o.lang, o.function);
        let file = |s: &mut String, path: &Path| {
            let name = path.file_name().unwrap_or(path.as_os_str());
            let _ = writeln!(
                s,
                "  file: {}, sha256 {}",
                name.to_string_lossy(),
                file_hash(path)
            );
        };
        if let Some(p) = project.view(i).original_path() {
            file(&mut s, &p);
        }
        for (label, cmd) in [("command", &o.cmd), ("program", &o.program)] {
            let Some(words) = cmd else { continue };
            let _ = writeln!(s, "  {label}: {}", words.join(" "));
            // A script that the command names is part of the original too.
            for w in words {
                let p = project.dir.join(w);
                if Path::new(w).is_relative() && p.is_file() {
                    file(&mut s, &p);
                }
            }
        }
    }
    crate::dependencies::append(project, &mut s, locking)?;
    Ok(s)
}

/// The hash of everything the user decided at the lock.
fn seal(lock: &Lock) -> Result<String> {
    let mut rest = lock.clone();
    rest.seal.clear();
    // It is made after the seal, and is of it.
    rest.signature.clear();
    Ok(hash(&serde_json::to_string(&rest)?))
}

pub enum LockState {
    Missing,
    Matches,
    Changed {
        locked: String,
        now: String,
    },
    /// The lock can't be relied on, and why.
    Broken(&'static str),
}

pub fn lock_state(project: &Project) -> Result<LockState> {
    let Some(lock) = &project.manifest.lock else {
        return Ok(LockState::Missing);
    };
    if lock.seal.is_empty() {
        return Ok(LockState::Broken(
            "it was made by a version that didn't record the original, so the user reviews and locks again",
        ));
    }
    if seal(lock)? != lock.seal || hash(&lock.contract) != lock.hash {
        return Ok(LockState::Broken(
            "it was edited in rattle-anything.json after the user locked it, so the user reviews and locks again",
        ));
    }
    let contract = contract_snapshot(project)?;
    let reference = reference(project)?;
    Ok(
        if contract == lock.contract && reference == lock.reference {
            LockState::Matches
        } else {
            LockState::Changed {
                locked: format!("{}{}", lock.contract, lock.reference),
                now: format!("{contract}{reference}"),
            }
        },
    )
}

pub fn show(project: &Project, signers: Option<&Path>) -> Result<Report> {
    let snap = contract_snapshot(project)?;
    let state = lock_state(project)?;
    let signed = match (&state, signers) {
        (LockState::Matches, _) | (LockState::Missing, Some(_)) => {
            Some(crate::sign::check(project, signers)?)
        }
        _ => None,
    };
    let status = match &state {
        LockState::Missing if signers.is_some() => {
            "NOT LOCKED, so nobody signed it, and you asked for a signature".to_string()
        }
        LockState::Missing => "not locked".to_string(),
        LockState::Matches => format!(
            "locked, unchanged. {}",
            signed.as_ref().map_or("", |s| s.text.as_str())
        ),
        LockState::Changed { .. } => "CHANGED since it was locked".to_string(),
        LockState::Broken(why) => format!("LOCK NOT VALID: {why}"),
    };
    let names: Vec<String> = project
        .all_units()
        .iter()
        .map(|u| format!("`{}`", u.unit))
        .collect();
    let mut text = format!(
        "Contract of {} ({status}):\n\n{}\nCompared with:\n{}",
        names.join(", "),
        review_view(&snap),
        reference(project)?
    );
    if let LockState::Changed { locked, now } = &state {
        text.push_str("\nChanges since the lock:\n");
        text.push_str(&line_diff(locked, now));
    }
    Ok(Report {
        ok: matches!(state, LockState::Matches | LockState::Missing) && signed.is_none_or(|s| s.ok),
        json: json!({"contract": snap, "reference": reference(project)?, "status": status}),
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

/// The recorded inputs of one unit that the user lets the port not answer.
#[derive(Default)]
pub struct Accept {
    /// Where the original gives no value of the type.
    pub excluded: Option<usize>,
    /// Where it does, and the port's `requires` refuses it.
    pub refused: Option<usize>,
}

/// Locks the contract. `accept` is for `unit`, or the first unit when none is named.
pub fn lock(
    project: &mut Project,
    accept: Accept,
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
    // What an earlier lock accepted carries over, unless someone edited it since.
    let mut previous = project.manifest.lock.clone();
    let mut dropped = "";
    if let Some(l) = &previous
        && !l.seal.is_empty()
        && seal(l)? != l.seal
    {
        previous = None;
        dropped = "The earlier lock was edited after the user made it, so nothing it accepted carries over.\n";
    }
    let first = project.manifest.unit.clone();
    let target = unit.unwrap_or(&first).to_string();
    project.views(Some(&target))?;
    let mut accepted_units = previous
        .as_ref()
        .map(|l| l.accepted_units.clone())
        .unwrap_or_default();
    let mut accepted_first = previous.as_ref().map(|l| l.accepted_excluded).unwrap_or(0);
    if let Some(n) = accept.excluded {
        if target == first {
            accepted_first = n;
        } else {
            accepted_units.insert(target.clone(), n);
        }
    }
    let mut accepted_refused = previous
        .as_ref()
        .map(|l| l.accepted_refused.clone())
        .unwrap_or_default();
    match accept.refused {
        Some(0) => {
            accepted_refused.remove(&target);
        }
        Some(n) => {
            accepted_refused.insert(target.clone(), n);
        }
        None => {}
    }
    let mut lock = Lock {
        reference: comparison(project, true)?,
        seal: String::new(),
        hash: hash(&snap),
        contract: snap.clone(),
        accepted_excluded: accepted_first,
        axioms: if axioms.is_empty() {
            previous.map(|l| l.axioms).unwrap_or_default()
        } else {
            axioms
        },
        accepted_units,
        accepted_refused,
        signature: String::new(),
    };
    lock.seal = seal(&lock)?;
    let refused: Vec<String> = lock
        .accepted_refused
        .iter()
        .map(|(u, n)| format!("{n} (`{u}`)"))
        .collect();
    let mut text = format!(
        "{dropped}Locked the contract of {}. The gate now refuses any change to it, to the specs or to the original.\n\
         Inputs that the port may leave out where the original gives no answer: {}. Where it does: {}. Axioms allowed: {}.\n\n{}\nCompared with:\n{}\n\
         Locking is the user's decision. `contract review` has it in plain words, with examples and the wrong\n\
         answers that it would still accept. `contract sign` adds a signature, which shows who agreed.\n",
        project
            .all_units()
            .iter()
            .map(|u| format!("`{}`", u.unit))
            .collect::<Vec<_>>()
            .join(", "),
        excluded_text(project, &lock),
        if refused.is_empty() {
            "none".to_string()
        } else {
            refused.join(", ")
        },
        if lock.axioms.is_empty() {
            "none".to_string()
        } else {
            lock.axioms.join(", ")
        },
        review_view(&snap),
        lock.reference
    );
    let untracked = crate::dependencies::untracked(project)?;
    if !untracked.is_empty() {
        let _ = write!(
            text,
            "\nThe lock doesn't cover these files, which the original uses or is built with: {}.\n\
             A change there goes unnoticed. `contract track DIR --auto` selects them, and then the user locks again.\n",
            crate::dependencies::named(&untracked)
        );
    }
    project.manifest.lock = Some(lock);
    project.save()?;
    Ok(Report {
        ok: true,
        json: json!({"hash": project.manifest.lock.as_ref().unwrap().hash, "untracked": untracked}),
        text,
    })
}

fn line_diff(old: &str, new: &str) -> String {
    let o: Vec<&str> = old.lines().collect();
    let n: Vec<&str> = new.lines().collect();
    let mut s = String::new();
    let before: std::collections::HashSet<_> = o.iter().copied().collect();
    let after: std::collections::HashSet<_> = n.iter().copied().collect();
    for l in &o {
        if !after.contains(l) {
            let _ = writeln!(s, "- {l}");
        }
    }
    for l in &n {
        if !before.contains(l) {
            let _ = writeln!(s, "+ {l}");
        }
    }
    s
}

/// The highest rung that every unit's function reaches, from the port's file and marks.
pub fn level_reached(project: &Project) -> Result<(Level, String)> {
    let functions = project.functions()?;
    let mut lowest: Option<(Level, String)> = None;
    for f in &functions {
        let (l, why) = unit_level(project, &f.name)?;
        let why = if functions.len() > 1 {
            format!("`{}`: {why}", f.name)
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
    let f = source::find_unit(&src, unit).with_context(|| root.display().to_string())?;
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

/// The steps that only Rattle's own build can pass.
pub const NEEDS_RATTLE: [&str; 2] = ["proofs", "requires"];

pub struct GateArgs {
    pub runner: PortRunner,
    pub held_out: usize,
    pub accept_excluded: Option<usize>,
    /// The keys that may sign the lock. With these, a lock that none of them signed fails.
    pub signers: Option<PathBuf>,
}

fn success_summary(level: Level, lock: &LockState) -> &'static str {
    match (level, lock) {
        (Level::Safe, LockState::Missing) => {
            "Gate passed at L0. Rattle checked memory safety. No contract was locked. Behavior matched on the inputs compared."
        }
        (Level::Safe, _) => {
            "Gate passed at L0. Rattle checked memory safety. The lock matched. Behavior matched on the inputs compared."
        }
        _ => {
            "Gate passed. Rattle checked that the port meets its locked contract, and it matched the original on every input tried."
        }
    }
}

pub fn gate(project: &Project, args: &GateArgs) -> Result<Report> {
    let fingerprint = crate::evidence::fingerprint(project)?;
    let mut comparisons = serde_json::Map::new();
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
    let lock = lock_state(project)?;
    let lock_status = match &lock {
        LockState::Missing => "missing",
        LockState::Matches => "matches",
        LockState::Changed { .. } => "changed",
        LockState::Broken(_) => "broken",
    };
    match &lock {
        LockState::Matches => {
            let s = crate::sign::check(project, args.signers.as_deref())?;
            push("contract", s.ok, format!("unchanged since it was locked. {}", s.text));
        }
        LockState::Missing if args.signers.is_some() => push(
            "contract",
            false,
            "not locked, so nobody signed what the port is compared with (`contract lock`, then `contract sign`)".into(),
        ),
        LockState::Missing if level > Level::Safe => push(
            "contract",
            false,
            "not locked: the user reads it in plain words (`rattle-anything contract review`), and locks it (`contract lock`)".into(),
        ),
        LockState::Missing => push(
            "contract",
            true,
            format!("L0 requires no lock. This port is unlocked, so check what the port is compared with:\n{}", reference(project)?.trim_end()),
        ),
        LockState::Broken(why) => push("contract", false, format!("the lock isn't valid: {why}")),
        LockState::Changed { locked, now } => push(
            "contract",
            false,
            format!("changed since it was locked; only the user relocks.\n{}", line_diff(locked, now)),
        ),
    }

    // 4-6. Recorded cases, the domain and held-out inputs, for each unit.
    let views = project.views(None)?;
    let multi = views.len() > 1;
    let mut rec = (true, Vec::new());
    let mut dom = (true, Vec::new());
    let mut held = (true, Vec::new());
    let mut shell = (true, Vec::new());
    let narrowed = crate::domain::narrowed_units(project)?;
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
        let got = check::run_port(v, &port, &sig, &recs)?;
        let c = check::compare_all(&sig, level, &recs, &got, "recorded");
        let stale = check::stale_answers(v, &recs)?;
        rec.0 &= c.passed() && stale.is_empty();
        let mut line = format!("{}/{} match", c.matched, c.compared());
        for d in &c.details {
            let _ = write!(line, "\n{d}");
        }
        if !stale.is_empty() {
            let _ = write!(
                line,
                "\n{} recorded answers aren't the original's. Run `rattle-anything record` again:",
                stale.len()
            );
            for d in stale.iter().take(10) {
                let _ = write!(line, "\n{d}");
            }
        }
        rec.1.push(name(line));

        let accepted = if v.sel == 0 {
            args.accept_excluded
                .unwrap_or_else(|| v.accepted_excluded())
        } else {
            v.accepted_excluded()
        };
        // An input where the original timed out is as unchecked as one where it failed.
        let left_out = c.excluded + c.skipped;
        let causes = match (c.excluded, c.skipped) {
            (e, 0) => format!("{e} recorded inputs where the original fails or overflows"),
            (0, t) => format!("{t} recorded inputs where the original timed out"),
            (e, t) => format!(
                "{left_out} recorded inputs where the original fails or overflows ({e}) or timed out ({t})"
            ),
        };
        dom.0 &= left_out == accepted;
        dom.1.push(name(if left_out == 0 && accepted == 0 {
            if narrowed.contains(&v.sel) {
                "the original answers every recorded input; `requires` says which the port takes"
                    .into()
            } else {
                "every recorded input is in the port's domain".into()
            }
        } else if left_out == accepted {
            format!("{causes} are left out of the port's domain, as the user accepted")
        } else {
            let unit_flag = if multi {
                format!(" --unit {}", v.manifest.unit)
            } else {
                String::new()
            };
            format!(
                "{causes} are left out of the port's domain; the user accepted {accepted}. Review them, then `contract lock --accept-excluded {left_out}{unit_flag}`"
            )
        }));

        if v.is_program() {
            let unit = &v.manifest.unit;
            match check::shell_check(v, &args.runner) {
                Ok(Some(s)) => {
                    shell.0 &= s.passed();
                    let what = if args.runner == PortRunner::Rattle {
                        match crate::shell::proof(v) {
                            p @ crate::shell::Proof::None(_) => {
                                crate::shell::means(&p, crate::program::Shape::of(&sig))
                            }
                            p => format!(
                                "Rattle proved it. {}",
                                crate::shell::means(&p, crate::program::Shape::of(&sig))
                            ),
                        }
                    } else {
                        "only a build by Rattle proves how it reads and prints".into()
                    };
                    shell.1.push(name(format!(
                        "the built program (shell/{unit}) matches {}/{} recorded cases end to end. {what}{}",
                        s.matched,
                        s.matched + s.mismatched,
                        if s.details.is_empty() {
                            String::new()
                        } else {
                            format!("\n{}", s.details.join("\n"))
                        }
                    )));
                }
                Ok(None) => {
                    shell.0 = false;
                    shell.1.push(name(format!(
                        "not run: the runner is {}, which serves only the function",
                        args.runner.label()
                    )));
                }
                Err(e) => {
                    shell.0 = false;
                    shell
                        .1
                        .push(name(format!("shell/{unit} doesn't build: {e:#}")));
                }
            }
        }

        let (h, n) = check::held_out(v, &port, args.held_out)?;
        comparisons.insert(
            v.manifest.unit.clone(),
            json!({
                "recorded": c, "stale_answers": stale.len(),
                "held_out": h, "distinct_held_out": n,
            }),
        );
        // With few possible inputs, the recording may hold them all, leaving none to hold out.
        if n == 0
            && let Some(every) = sig.input_count()
            && recs
                .iter()
                .map(|r| crate::inputs::key(&sig, &r.args))
                .collect::<std::collections::HashSet<_>>()
                .len() as u128
                == every
        {
            held.1.push(name(format!(
                "nothing to hold out: the recording has all {} inputs the signature allows",
                every
            )));
            continue;
        }
        held.0 &= h.enough();
        held.1.push(name(format!(
            "{}{}",
            h.line("fresh and perturbed inputs "),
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
    let mut proved = false;
    if args.runner == PortRunner::Rattle {
        let (ok, log) = runners::bazel_build(&project.dir, &runners::port_label(&project.dir))?;
        proved = ok;
        let axioms: Vec<&str> = log
            .lines()
            .filter(|l| l.to_lowercase().contains("axiom"))
            .collect();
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
        push("proofs", ok, detail);
    } else {
        push(
            "proofs",
            false,
            format!(
                "not checked: the runner is {}. Only Rattle's own build (`--runner rattle`) checks proofs",
                args.runner.label()
            ),
        );
    }

    // 8. What `requires` leaves out, which the proofs take as given.
    if !narrowed.is_empty() {
        let of_files = narrowed
            .iter()
            .any(|&i| project.view(i).sig().is_ok_and(|s| s.reads_files));
        let (ok, detail) = if proved || of_files {
            requires_step(project, &narrowed)?
        } else if args.runner == PortRunner::Rattle {
            (false, "not checked, since the port doesn't prove".into())
        } else {
            (
                false,
                format!(
                    "not checked: the runner is {}. Only Rattle can tell which inputs the port's `requires` allows",
                    args.runner.label()
                ),
            )
        };
        push("requires", ok, detail);
    }

    // 9. What the contract leaves open. Only a person can say whether that is right, so it doesn't fail.
    if level == Level::Correct && args.runner == PortRunner::Rattle {
        let (look, detail) = crate::strength::step(project)?;
        steps.push(Step {
            name: "strength",
            status: if look { "note" } else { "pass" },
            detail,
        });
    }

    let passed = steps.iter().all(|s| s.status != "fail");
    let mut text = String::new();
    let names: Vec<String> = project
        .all_units()
        .iter()
        .map(|u| format!("`{}`", u.unit))
        .collect();
    let _ = writeln!(
        text,
        "Gate for {} at {level}: {}\n",
        match &names[..] {
            [first, rest @ ..] if rest.len() >= MANY =>
                format!("{first} and {} others", rest.len()),
            _ => names.join(", "),
        },
        level.claim()
    );
    for s in &steps {
        let mark = match s.status {
            "pass" => "pass",
            "note" => "NOTE",
            _ => "FAIL",
        };
        let mut lines = together(&s.detail).into_iter();
        let _ = writeln!(
            text,
            "{mark}  {:<9} {}",
            s.name,
            lines.next().unwrap_or_default()
        );
        for l in lines {
            let _ = writeln!(text, "                {l}");
        }
    }
    let behavior_ok = steps
        .iter()
        .filter(|s| !NEEDS_RATTLE.contains(&s.name))
        .all(|s| s.status != "fail");
    if passed {
        let _ = writeln!(text, "\n{}", success_summary(level, &lock));
        if steps.iter().any(|s| s.status == "note") {
            let _ = writeln!(
                text,
                "The contract may allow other answers too: see `strength`, and decide whether that is what you meant (`rattle-anything contract review`)."
            );
        }
    } else if behavior_ok && args.runner != PortRunner::Rattle {
        let _ = writeln!(
            text,
            "\nNot passed: every behavior check passes, but no proof was checked. Run the gate with Rattle's toolchain (`--runner rattle`)."
        );
    } else {
        let _ = writeln!(text, "\nGate not passed.");
    }
    let units: Vec<String> = project.all_units().into_iter().map(|u| u.unit).collect();
    let json = json!({
        "unit": project.manifest.unit, "units": units, "level": level.name(),
        "passed": passed, "runner": args.runner.label(), "steps": steps,
        "fingerprint": fingerprint, "comparisons": comparisons, "lock_status": lock_status,
    });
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

/// Whether each unit's `requires` allows the recorded inputs that the original answers, but for
/// as many as the user accepted.
fn requires_step(project: &Project, narrowed: &[usize]) -> Result<(bool, String)> {
    for &i in narrowed {
        let view = project.view(i);
        if view.sig()?.reads_files {
            return Ok((
                false,
                format!(
                    "`{}`: a program that reads files takes no `requires`, on either function. Anyone can run it on any files, so say in its answer what it does with those that it can't use",
                    view.manifest.unit
                ),
            ));
        }
    }
    let (domains, why) = crate::domain::check(project, narrowed)?;
    let mut ok = true;
    let mut lines = Vec::new();
    for d in &domains {
        let view = project.view(d.unit);
        let unit = &view.manifest.unit;
        let accepted = view.accepted_refused();
        let n = d.refused.len();
        ok &= n == accepted;
        if n == 0 && accepted == 0 {
            lines.push(format!(
                "`{unit}`: Rattle proved that `requires` allows each of the {} recorded inputs that the original answers",
                d.answered
            ));
            continue;
        }
        let mut line = format!(
            "`{unit}`: the original answers {} recorded inputs, and Rattle can't show that `requires` allows {n} of them; the user accepted {accepted}",
            d.answered
        );
        for r in d.refused.iter().take(5) {
            let _ = write!(line, "\n- {r}");
        }
        if n > 5 {
            let _ = write!(line, "\n... and {} more", n - 5);
        }
        if n != accepted {
            let flag = if project.is_multi() {
                format!(" --unit {unit}")
            } else {
                String::new()
            };
            let _ = write!(
                line,
                "\nWeaken the `requires`, or have the user review what it leaves out, then `contract lock --accept-refused {n}{flag}`"
            );
        }
        lines.push(line);
    }
    if let Some(log) = why {
        lines.push(format!("The build of the calls failed:\n{log}"));
    }
    Ok((ok, lines.join("\n")))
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
/// From how many functions on the gate's text names the first and counts the others.
const MANY: usize = 4;

/// The lines of a step, with one for all the functions of which it says the same, if there are many.
/// Whatever differs keeps a line of its own.
fn together(detail: &str) -> Vec<String> {
    let split = |l: &str| -> Option<(String, String)> {
        let (name, said) = l.strip_prefix('`')?.split_once("`: ")?;
        Some((name.to_string(), said.to_string()))
    };
    let lines: Vec<(&str, Option<(String, String)>)> =
        detail.lines().map(|l| (l, split(l))).collect();
    let mut out = vec![];
    let mut told: Vec<&str> = vec![];
    for (line, parts) in &lines {
        let Some((name, said)) = parts else {
            out.push(line.to_string());
            continue;
        };
        if told.contains(&said.as_str()) {
            continue;
        }
        let same = lines
            .iter()
            .filter(|(_, p)| p.as_ref().is_some_and(|(_, s)| s == said))
            .count();
        if same > MANY {
            told.push(said);
            out.push(format!("`{name}` and {} others: {said}", same - 1));
        } else {
            out.push(line.to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn successful_gate_distinguishes_an_optional_lock_from_a_proof() {
        let safe = success_summary(Level::Safe, &LockState::Missing);
        assert!(safe.contains("memory safety") && safe.contains("No contract was locked"));
        assert!(!safe.contains("locked contract"));
        let locked = success_summary(Level::Safe, &LockState::Matches);
        assert!(locked.contains("memory safety") && locked.contains("lock matched"));
        for level in [Level::PanicFree, Level::Total, Level::Correct] {
            assert!(success_summary(level, &LockState::Matches).contains("locked contract"));
        }
    }

    #[test]
    fn the_same_of_many_functions_is_said_once() {
        let mut detail: Vec<String> = (0..6).map(|i| format!("`f{i}`: 200/200 match")).collect();
        detail.insert(3, "`odd`: 199/200 match".into());
        detail.insert(4, "      input 7: [1]".into());
        assert_eq!(
            together(&detail.join("\n")),
            [
                "`f0` and 5 others: 200/200 match",
                "`odd`: 199/200 match",
                "      input 7: [1]"
            ]
        );
        // A few keep a line each.
        assert_eq!(together("`a`: ok\n`b`: ok").len(), 2);
    }
}
