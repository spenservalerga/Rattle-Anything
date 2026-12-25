//! `goals`: what Rattle can't prove yet, without the build's chatter.
//!
//! It runs the port's `.dev` target, which answers in seconds and isn't a verdict: only the gate's
//! build checks the whole proof.

use crate::check::Report;
use crate::project::Project;
use crate::runners;
use anyhow::{Result, bail};
use serde::Serialize;
use serde_json::json;
use std::fmt::Write;

/// How much of a goal the list shows. A loop's goals name every variable, and get long.
const SHORT: usize = 240;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Goal {
    pub name: String,
    pub line: usize,
    pub goal: String,
}

/// A function with open goals, and all that Rattle says about them.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Open {
    pub function: String,
    /// The file and line of the function.
    pub at: String,
    pub goals: Vec<Goal>,
    pub text: String,
}

/// The functions with open goals, and the errors that aren't goals.
pub fn parse(log: &str) -> (Vec<Open>, Vec<String>) {
    let mut open = Vec::new();
    let mut errors = Vec::new();
    let mut lines = log.lines().peekable();
    while let Some(first) = lines.next() {
        if !first.starts_with("error") {
            continue;
        }
        let mut text = first.to_string();
        while let Some(l) = lines.next_if(|l| !l.starts_with(|c: char| c.is_ascii_alphabetic())) {
            text.push('\n');
            text.push_str(l);
        }
        let text = text.trim_end().to_string();
        let function = first
            .strip_prefix("error: `")
            .and_then(|r| r.split_once('`'))
            .filter(|(_, rest)| rest.starts_with(" has goals"))
            .map(|(name, _)| name.to_string());
        let Some(function) = function else {
            errors.push(text);
            continue;
        };
        let at = text
            .lines()
            .find_map(|l| l.trim_start().strip_prefix("--> "))
            .unwrap_or("")
            .to_string();
        let goals = text.lines().filter_map(goal).collect();
        open.push(Open {
            function,
            at,
            goals,
            text,
        });
    }
    (open, errors)
}

/// `    goal NAME, line N : WHAT`
fn goal(line: &str) -> Option<Goal> {
    let rest = line.strip_prefix("    goal ")?;
    let (name, rest) = rest.split_once(", line ")?;
    let (n, goal) = rest.split_once(" : ")?;
    Some(Goal {
        name: name.into(),
        line: n.trim().parse().ok()?,
        goal: goal.into(),
    })
}

fn short(s: &str) -> String {
    if s.chars().count() <= SHORT {
        return s.into();
    }
    let mut out: String = s.chars().take(SHORT).collect();
    out.push('…');
    out
}

fn count(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// The report on a log, whole for `function` if one is named.
fn report(log: &str, succeeded: bool, function: Option<&str>) -> Result<Report> {
    let (open, errors) = parse(log);
    if !succeeded && open.is_empty() && errors.is_empty() {
        bail!(
            "Rattle didn't get as far as the port's goals:\n{}",
            crate::runner::tail(log, 30)
        );
    }
    let mut text = String::new();
    for e in &errors {
        // Rattle spells out whole types, and one can take a page.
        for l in e.lines() {
            let _ = writeln!(text, "{}", short(l));
        }
        text.push('\n');
    }
    let total: usize = open.iter().map(|o| o.goals.len()).sum();
    match function.map(|f| (f, open.iter().find(|o| o.function == f))) {
        Some((_, Some(o))) => {
            let _ = writeln!(text, "{}", o.text);
        }
        Some((f, None)) if errors.is_empty() => {
            let _ = writeln!(text, "`{f}` has no open goal.");
        }
        _ => {
            for o in &open {
                let _ = writeln!(text, "`{}`, {}", o.function, o.at);
                for g in &o.goals {
                    let _ = writeln!(
                        text,
                        "  line {}, {}\n      {}",
                        g.line,
                        g.name,
                        short(&g.goal)
                    );
                }
            }
        }
    }
    if let Some(o) = open.first() {
        let _ = writeln!(
            text,
            "\n{} open, in {}. `--function {}` shows the facts it may use and how to answer it.\nIf a goal is false, the code, its contract or an invariant is wrong: no proof will help.",
            count(total, "goal"),
            count(open.len(), "function"),
            o.function
        );
    } else if errors.is_empty() {
        text.push_str(
            "No goal is open. This isn't a verdict: the gate's build checks the whole proof.\n",
        );
    } else {
        text.push_str("Rattle stopped at this, so there may be goals that it didn't get to.\n");
    }
    Ok(Report {
        text,
        ok: open.is_empty() && errors.is_empty(),
        json: json!({"open": total, "functions": open, "errors": errors}),
    })
}

pub fn goals(project: &Project, function: Option<&str>) -> Result<Report> {
    let (ok, log) = trial(project)?;
    report(&log, ok, function)
}

/// Rattle's quick look at the port: whether it found nothing to prove, and its log.
pub fn trial(project: &Project) -> Result<(bool, String)> {
    runners::needs_bazel()?;
    let label = format!("{}.dev", runners::port_label(&project.dir));
    runners::bazel(&project.dir, "run", &label)
}

/// What is open now, for a program to go on with.
#[derive(Debug, Clone, Default)]
pub struct Look {
    pub open: Vec<Open>,
    pub errors: Vec<String>,
}

impl Look {
    pub fn count(&self) -> usize {
        self.open.iter().map(|o| o.goals.len()).sum()
    }

    pub fn done(&self) -> bool {
        self.open.is_empty() && self.errors.is_empty()
    }

    /// Less is better. Rattle may not get to some goals because of an error, so any error is worse than any number
    /// of open goals. Goals count by their functions: an invariant, which a loop's proof starts with, brings goals of
    /// its own, and is progress all the same.
    pub fn rank(&self) -> (usize, usize) {
        (self.errors.len(), self.open.len())
    }

    pub fn words(&self) -> String {
        match (self.errors.len(), self.count()) {
            (0, 0) => "no goal open".into(),
            (0, n) => format!(
                "{} open, in {}",
                count(n, "goal"),
                count(self.open.len(), "function")
            ),
            (e, 0) => count(e, "error"),
            (e, n) => format!("{}, {} open besides", count(e, "error"), count(n, "goal")),
        }
    }
}

pub fn look(project: &Project) -> Result<Look> {
    let (ok, log) = trial(project)?;
    let (open, errors) = parse(&log);
    if !ok && open.is_empty() && errors.is_empty() {
        bail!(
            "Rattle didn't get as far as the port's goals:\n{}",
            crate::runner::tail(&log, 30)
        );
    }
    Ok(Look { open, errors })
}

#[cfg(test)]
mod tests {
    use super::*;

    // From real runs, with the paths and most facts cut.
    const OPEN: &str = "INFO: Running command line: bazel-bin/port.dev\nerror: `ease` has goals that its tactic doesn't prove\n  --> src/lib.rt:24:1\n   |\n24 | fn ease(t: u64) -> u64\n   | ^\n      args : { t : ℕ; }\n    goal returns-clause-is, line 29 : ⟦result ≡ specs.ease t⟧ where t = args.t\n      -- no longer known: a\n    goal returns-clause-small, line 29 : ⟦result ≤ 256⟧\n    if a goal is false, fix the code, its contract or an invariant\n\n      ease-returns-clause-is known = grind_qf\nerror: `mix` has goals that its tactic doesn't prove\n  --> src/lib.rt:35:1\n    goal returns, line 40 : ⟦a⟧\nfound 2 errors\n";

    #[test]
    fn lists_goals_and_shows_one_function() {
        let (open, errors) = parse(OPEN);
        assert!(errors.is_empty());
        assert_eq!(open.len(), 2);
        assert_eq!(open[0].at, "src/lib.rt:24:1");
        assert_eq!(open[0].goals.len(), 2);
        assert_eq!(open[0].goals[1].name, "returns-clause-small");
        assert_eq!(open[0].goals[1].line, 29);
        assert!(!open[0].text.contains("found"));

        let all = report(OPEN, false, None).unwrap();
        assert!(!all.ok);
        assert!(
            all.text.contains("3 goals open, in 2 functions"),
            "{}",
            all.text
        );
        assert!(!all.text.contains("args : {"), "{}", all.text);
        let one = report(OPEN, false, Some("ease")).unwrap();
        assert!(!one.ok);
        assert!(one.text.contains("args : {") && one.text.contains("known = grind_qf"));
        assert!(!one.text.contains("line 40"));
        let done = report(OPEN, false, Some("pack")).unwrap();
        assert!(done.text.contains("`pack` has no open goal"));
        assert!(!done.ok, "others have some");
    }

    #[test]
    fn an_error_is_no_goal() {
        let log = "error: nothing named `wdth` is in scope\n  --> src/lib.rt:39:17\n   |\n39 |     let x = i % wdth;\n   |                 ^^^^\nfound 1 error\n";
        let r = report(log, false, Some("step")).unwrap();
        assert!(!r.ok);
        assert!(r.text.contains("--> src/lib.rt:39:17"));
        assert!(!r.text.contains("no open goal"), "{}", r.text);
    }

    #[test]
    fn a_broken_build_is_not_a_proof() {
        assert!(report("ERROR: No space left on device\n", false, None).is_err());
        let r = report("port passes its trial.\n", true, None).unwrap();
        assert!(r.ok && r.text.contains("isn't a verdict"));
    }
}
