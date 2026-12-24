//! `prove`: a command, most likely an AI, that answers Rattle's open goals until Rattle accepts them.
//!
//! Each round it gets the goals that are open, the facts that each may use and what its last try led to. It may write
//! in `proofs/`, and in `src/` only with `--code`. Whatever else it touches goes back to what it was, the contract
//! first of all: a proof of an easier contract shows nothing. A round that leaves more open than there was goes to
//! `.rattle-anything/prove/`, and the best state so far comes back.
//!
//! What it writes needs no trust. Rattle checks it, and only the whole gate says that the port is proved.

use crate::check::{self, Report};
use crate::explain;
use crate::gate::{self, GateArgs, LockState};
use crate::goals::{self, Look};
use crate::project::{Level, MANIFEST, Project};
use crate::runners::{self, PortRunner};
use crate::writer::{self, Files};
use anyhow::{Context, Result, bail};
use serde::Serialize;
use serde_json::json;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// What isn't the writer's to change, but for `src` with `--code`.
const GIVEN: [&str; 13] = [
    MANIFEST,
    "specs",
    "lemmas",
    "versions",
    "src",
    "harness",
    "shell",
    "BUILD.bazel",
    "MODULE.bazel",
    ".bazelrc",
    ".bazelversion",
    // Bazel's launcher would run these in its own place.
    "tools",
    ".bazeliskrc",
];
/// How much of the goals a brief shows. One goal's facts can take pages.
const SPACE: usize = 60_000;

pub struct Args {
    /// The writer, run in the port's folder with what to do on stdin. Without it, that is only shown.
    pub with: Option<String>,
    pub rounds: usize,
    /// How long one round may take.
    pub minutes: u64,
    /// Whether the writer may change `src/` too.
    pub code: bool,
}

#[derive(Debug, Clone, Serialize)]
struct Round {
    number: usize,
    /// What was open after it.
    left: String,
    goals: usize,
    errors: usize,
    kept: bool,
    seconds: u64,
    note: String,
}

/// The try before this one, for the next brief.
#[derive(Default)]
struct Last {
    /// What the writer did that didn't count.
    remarks: Vec<String>,
    /// Where its files are and what Rattle said, if they went back.
    refused: Option<(PathBuf, Look)>,
}

pub fn prove(project: &Project, args: &Args) -> Result<Report> {
    if project.manifest.level < Level::PanicFree {
        bail!(
            "at {} there is nothing to prove. `rattle-anything level {} 1` asks for a port that can't panic",
            project.manifest.level,
            project.dir.display()
        );
    }
    let locked = match gate::lock_state(project)? {
        LockState::Matches => true,
        LockState::Missing => false,
        _ => bail!(
            "the contract isn't the one that was locked. `rattle-anything contract check {}` says more. Put it back, or have the user review and lock it again",
            project.dir.display()
        ),
    };
    runners::needs_bazel()?;
    behaves(project)?;
    let mut best = goals::look(project)?;
    let mut text = format!("At the start: {}.\n", best.words());
    let mut rounds: Vec<Round> = Vec::new();
    if best.done() {
        return finish(project, text, rounds, &mut best, locked);
    }
    let Some(command) = &args.with else {
        return Ok(Report {
            text: brief(project, args, &best, &Last::default())?,
            ok: false,
            json: json!({"proved": false, "open": best.count(), "errors": best.errors}),
        });
    };
    let contract = gate::contract_snapshot(project)?;
    let home = project.state().join("prove");
    if home.exists() {
        std::fs::remove_dir_all(&home).with_context(|| format!("clearing {}", home.display()))?;
    }
    let ours: &[&str] = if args.code {
        &["proofs", "src"]
    } else {
        &["proofs"]
    };
    let mut last = Last::default();
    for number in 1..=args.rounds.max(1) {
        eprintln!(
            "round {number} of {}: {}. Running `{command}`",
            args.rounds.max(1),
            best.words()
        );
        let given = Files::read(&project.dir, &given(project, args.code)?)?;
        let was = Files::read(&project.dir, ours)?;
        let start = Instant::now();
        let ran = writer::run(
            command,
            &project.dir,
            brief(project, args, &best, &last)?,
            Some(Duration::from_secs(60 * args.minutes.max(1))),
        );
        let seconds = start.elapsed().as_secs();
        last = Last::default();
        // First of all, whatever became of the writer.
        let touched = given.changed()?;
        given.put_back()?;
        let ran = ran?;
        if !touched.is_empty() {
            last.remarks.push(format!(
                "You changed {}, which isn't yours to change. It is back as it was.",
                list(&touched)
            ));
        }
        if args.code && gate::contract_snapshot(project).ok().as_ref() != Some(&contract) {
            was.put_back()?;
            last.remarks.push(
                "You changed the contract in src/. All of your changes of that round were undone."
                    .into(),
            );
        }
        match ran.success {
            None => last.remarks.push(format!(
                "Your time was up after {} minutes.",
                args.minutes.max(1)
            )),
            Some(false) => last.remarks.push("Your command failed.".into()),
            Some(true) => {}
        }
        let note = ran.said.unwrap_or_default();
        let mut round = Round {
            number,
            left: String::new(),
            goals: best.count(),
            errors: best.errors.len(),
            kept: false,
            seconds,
            note,
        };
        if was.changed()?.is_empty() {
            if ran.success == Some(false) && rounds.is_empty() {
                bail!("`{command}` failed and wrote nothing");
            }
            let names: Vec<String> = ours.iter().map(|n| format!("`{n}/`")).collect();
            last.remarks
                .push(format!("Nothing changed in {}.", names.join(" or ")));
            round.left = "nothing written".into();
            let _ = writeln!(text, "{}", told(&round, &last));
            rounds.push(round);
            continue;
        }
        let mut now = goals::look(project)?;
        round.goals = now.count();
        round.errors = now.errors.len();
        if now.done() {
            let judged = judge(project)?;
            if judged.proved {
                round.left = "the gate's build accepts the whole proof".into();
                round.kept = true;
                let _ = writeln!(text, "{}", told(&round, &last));
                rounds.push(round);
                return Ok(proved(text, &rounds, judged, locked));
            }
            // The trial isn't the verdict.
            now.errors.push(judged.why);
            round.errors = 1;
        }
        round.left = now.words();
        round.kept = now.rank() <= best.rank();
        if round.kept {
            best = now;
        } else {
            let aside = home.join(number.to_string());
            for (path, bytes) in writer::read_files(&project.dir, ours)? {
                let to = aside.join(path);
                std::fs::create_dir_all(to.parent().context("a file's folder")?)?;
                std::fs::write(to, bytes)?;
            }
            was.put_back()?;
            last.refused = Some((aside, now));
        }
        let _ = writeln!(text, "{}", told(&round, &last));
        rounds.push(round);
    }
    finish(project, text, rounds, &mut best, locked)
}

fn list(paths: &[PathBuf]) -> String {
    let some: Vec<String> = paths
        .iter()
        .take(5)
        .map(|p| format!("`{}`", p.display()))
        .collect();
    let more = paths.len().saturating_sub(5);
    if more > 0 {
        return format!("{} and {more} more", some.join(", "));
    }
    some.join(", ")
}

/// The files that go back after each round. The recordings are among them, so that no answer can be bent to fit.
fn given(project: &Project, code: bool) -> Result<Vec<PathBuf>> {
    let mut all: Vec<PathBuf> = GIVEN
        .iter()
        .filter(|n| !(code && **n == "src"))
        .map(PathBuf::from)
        .collect();
    for view in project.views(None)? {
        all.push(view.cases_path().strip_prefix(&project.dir)?.to_path_buf());
    }
    Ok(all)
}

/// A proof of a port that gives wrong answers can't be found, so look at those first. The preview takes seconds, and
/// where it can't compile a port, the gate at the end sees to it.
fn behaves(project: &Project) -> Result<()> {
    for view in project.views(None)? {
        check::load_cases(&view)?;
        let Ok(r) = check::diff(&view, &PortRunner::Preview) else {
            continue;
        };
        if !r.ok {
            bail!(
                "the port doesn't do what the original does yet, so no proof will help:\n{}",
                r.text.trim_end()
            );
        }
    }
    Ok(())
}

struct Judged {
    proved: bool,
    /// The first step that fails, but for a contract that nobody has locked yet.
    why: String,
    gate: Report,
}

fn judge(project: &Project) -> Result<Judged> {
    let gate = gate::gate(
        project,
        &GateArgs {
            runner: PortRunner::Rattle,
            held_out: 100,
            accept_excluded: None,
            signers: crate::sign::signers(None),
        },
    );
    let gate = match gate {
        Ok(r) => r,
        Err(e) => {
            let log = format!("{e:#}");
            if !runners::blames_the_source(&log) {
                return Err(e);
            }
            return Ok(Judged {
                proved: false,
                why: log,
                gate: Report {
                    text: String::new(),
                    ok: false,
                    json: json!({}),
                },
            });
        }
    };
    let unlocked = matches!(gate::lock_state(project)?, LockState::Missing);
    let why = gate.json["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|s| s["status"] == "fail" && !(unlocked && s["name"] == "contract"))
        .map(|s| {
            format!(
                "error: the trial finds nothing, but the gate's step `{}` fails:\n{}",
                s["name"].as_str().unwrap_or_default(),
                s["detail"].as_str().unwrap_or_default()
            )
        });
    Ok(Judged {
        proved: why.is_none(),
        why: why.unwrap_or_default(),
        gate,
    })
}

fn told(r: &Round, last: &Last) -> String {
    let mut s = format!("Round {}, {}: {}", r.number, clock(r.seconds), r.left);
    if last.refused.is_some() {
        s.push_str(". That is worse than before, so the last state came back");
    }
    s.push('.');
    if !r.note.is_empty() {
        let _ = write!(s, " It said: {}", r.note);
    }
    for m in &last.remarks {
        let _ = write!(s, "\n  {m}");
    }
    s
}

fn clock(seconds: u64) -> String {
    match seconds {
        s if s < 120 => format!("{s} s"),
        s => format!("{} min", (s + 30) / 60),
    }
}

fn proved(mut text: String, rounds: &[Round], judged: Judged, locked: bool) -> Report {
    text.push('\n');
    text.push_str(if locked {
        "Proved: the whole gate passes, against the locked contract.\n"
    } else {
        "Proved: every other step of the gate passes. Nobody has locked the contract yet, so a person has to read what was proved: `rattle-anything contract review`, then `contract lock`.\n"
    });
    Report {
        text,
        ok: true,
        json: json!({"proved": true, "locked": locked, "rounds": rounds, "gate": judged.gate.json}),
    }
}

/// The end without a proof, or the check of one that was there from the start.
fn finish(
    project: &Project,
    mut text: String,
    rounds: Vec<Round>,
    best: &mut Look,
    locked: bool,
) -> Result<Report> {
    if best.done() {
        let judged = judge(project)?;
        if judged.proved {
            return Ok(proved(text, &rounds, judged, locked));
        }
        best.errors.push(judged.why);
    }
    let _ = write!(
        text,
        "\nNot proved: {}. The port has the best state so far. `rattle-anything goals {}` lists what is open.\n",
        best.words(),
        project.dir.display()
    );
    for e in &best.errors {
        let _ = writeln!(text, "\n{}", crate::runner::tail(e, 30));
    }
    Ok(Report {
        text,
        ok: false,
        json: json!({"proved": false, "open": best.count(), "errors": best.errors, "rounds": rounds}),
    })
}

/// What the writer has to know.
fn brief(project: &Project, args: &Args, now: &Look, last: &Last) -> Result<String> {
    let m = &project.manifest;
    let mut s = format!(
        "Prove the port in this folder: `{}`, at {} ({}). It is written in Rattle, a language like Rust whose compiler \
         checks proofs in a language called AnTT. Rattle can't prove all of it by itself. Answer what is left, listed below.\n\n",
        m.unit,
        m.level,
        m.level.claim()
    );
    if args.code {
        s.push_str("- Change only proofs/ and src/, and in src/ not the contract of any function that others call. The port has to give the same answers as before.\n");
    } else {
        s.push_str("- Change only proofs/. Loop invariants go in proofs/Invariants.antt, lemmas and answers in proofs/Lib.antt. The code is right on every recorded input.\n");
    }
    s.push_str(
        "- The contract, specs/, lemmas/, rattle-anything.json and the rest are the user's, and go back to what they were if you change them. Don't lock the contract.\n\
         - `rattle-anything goals .` lists what is open, in seconds. `rattle-anything goals . --function NAME` shows the facts that each goal of one function may use, by name. Use it after each change, and go on until nothing is open.\n\
         - Don't assume anything without proof: no axioms, and nothing marked `unproved`. The gate refuses those.\n\
         - Your files are kept if no more functions have open goals than before. An error is worse than an open goal, so leave none.\n\
         - If a goal is false, say so and give an example, in the last line that you print.\n\
         - Make the last line of your output a few words on what you did.\n",
    );
    if let Some(home) = project.rattle_home() {
        let _ = writeln!(
            s,
            "- Rattle's own guides are in {0}/skills: rattle/SKILL.md and antt/SKILL.md. Its library's lemmas are under {0}/rattle/library, in folders called Lemmas.",
            home.display()
        );
    }
    for r in &last.remarks {
        let _ = writeln!(s, "\n{r}");
    }
    if let Some((aside, look)) = &last.refused {
        let _ = write!(
            s,
            "\nYour last try left {}, which is worse than before, so it isn't in place. It is in {}: take what was good about it. What Rattle said:\n\n",
            look.words(),
            aside.strip_prefix(&project.dir).unwrap_or(aside).display()
        );
        s.push_str(&open_text(look, SPACE / 4));
    }
    let _ = write!(s, "\n## What is open now: {}\n\n", now.words());
    s.push_str(&open_text(now, SPACE));
    let _ = write!(
        s,
        "\n## The contract, with the spec\n\n{}\n",
        gate::contract_snapshot(project)?
    );
    if let Some(guide) = explain::explain("proofs") {
        s.push('\n');
        s.push_str(&guide);
    }
    Ok(s)
}

/// Rattle's words on errors and goals, as far as there is space. What doesn't fit is only named.
fn open_text(look: &Look, space: usize) -> String {
    let mut s = String::new();
    let mut left_out = Vec::new();
    for e in &look.errors {
        let e: String = e.chars().take(space / 4).collect();
        if s.len() + e.len() < space {
            let _ = writeln!(s, "{e}\n");
        }
    }
    for o in &look.open {
        if s.len() + o.text.len() < space {
            let _ = writeln!(s, "{}\n", o.text);
        } else {
            left_out.push(format!("`{}` ({})", o.function, o.goals.len()));
        }
    }
    if !left_out.is_empty() {
        let _ = writeln!(
            s,
            "Too long to show here, with how many goals each: {}. `rattle-anything goals . --function NAME` has them.",
            left_out.join(", ")
        );
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goals::{Goal, Open};

    fn open(function: &str, goals: usize, text: usize) -> Open {
        Open {
            function: function.into(),
            at: "src/lib.rt:1:1".into(),
            goals: (0..goals)
                .map(|i| Goal {
                    name: format!("g{i}"),
                    line: 1,
                    goal: "x".into(),
                })
                .collect(),
            text: "t".repeat(text),
        }
    }

    #[test]
    fn an_error_is_worse_than_any_goal() {
        let look = |open: Vec<Open>, errors: usize| Look {
            open,
            errors: vec!["error: e".into(); errors],
        };
        let start = look(vec![open("f", 9, 10)], 0);
        // An invariant brings goals of its own.
        assert!(look(vec![open("f", 12, 10)], 0).rank() <= start.rank());
        assert!(look(vec![open("f", 1, 10), open("g", 1, 10)], 0).rank() > start.rank());
        // Rattle stopped at the error, so what is open besides says little.
        assert!(look(vec![], 1).rank() > start.rank());
        assert!(look(vec![], 0).done() && !look(vec![], 1).done());
        assert_eq!(
            look(vec![open("f", 1, 1)], 2).words(),
            "2 errors, 1 goal open besides"
        );
    }

    #[test]
    fn a_brief_names_what_does_not_fit() {
        let l = Look {
            open: vec![open("long", 3, 5000), open("short", 1, 10)],
            errors: vec![],
        };
        let t = open_text(&l, 1000);
        assert!(
            t.contains("tttttttttt\n") && t.contains("`long` (3)"),
            "{t}"
        );
    }
}
