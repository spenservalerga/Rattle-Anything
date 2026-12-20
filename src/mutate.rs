//! `mutate`: plant small bugs in the port and check that something catches each one.
//!
//! The `rattle` skill's warning is the reason: "A contract can be too weak and still prove." A
//! mutant that the recorded cases miss means the cases are thin. A mutant that still proves
//! means the contract lets a wrong program through.

use crate::check::{self, Report, Verdict};
use crate::project::{Level, Project};
use crate::runner::{self, Case};
use crate::runners::{self, PortRunner};
use crate::source::{self, is_ident_byte, mask};
use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::json;
use std::fmt::Write;
use std::path::PathBuf;
use std::process::Command;

#[derive(Clone, Debug, Serialize)]
pub struct Mutant {
    pub at: usize,
    pub line: usize,
    pub from: String,
    pub to: String,
}

const SWAPS: &[(&str, &str)] = &[
    (" < ", " <= "),
    (" <= ", " < "),
    (" > ", " >= "),
    (" >= ", " > "),
    (" == ", " != "),
    (" != ", " == "),
    (" + ", " - "),
    (" - ", " + "),
    (" * ", " + "),
    (" / ", " * "),
    (" % ", " / "),
    (" && ", " || "),
    (" || ", " && "),
    // Methods that take and give the same types, so the mutant still compiles.
    (".min(", ".max("),
    (".max(", ".min("),
    (".saturating_add(", ".saturating_sub("),
    (".saturating_sub(", ".saturating_add("),
    (".wrapping_add(", ".wrapping_sub("),
    (".wrapping_sub(", ".wrapping_add("),
    (".wrapping_mul(", ".wrapping_add("),
    (".checked_add(", ".checked_sub("),
    (".checked_sub(", ".checked_add("),
];

/// Mutation sites in the body of `unit`, outside strings, comments, `prove!` and `ghost` blocks.
pub fn mutants(src: &str, unit: &str) -> Vec<Mutant> {
    let Some(f) = source::find_fn(src, unit) else {
        return vec![];
    };
    let code = mask(src);
    let (lo, hi) = (f.body_open + 1, f.body_close);
    let skip = ghost_ranges(&code, lo, hi);
    let inside_skip = |i: usize| skip.iter().any(|(a, b)| i >= *a && i < *b);
    let line = |i: usize| src[..i].matches('\n').count() + 1;
    let mut out = Vec::new();
    for (from, to) in SWAPS {
        let mut i = lo;
        while let Some(off) = code[i..hi].find(from) {
            let at = i + off;
            i = at + from.len();
            if inside_skip(at) {
                continue;
            }
            out.push(Mutant {
                at,
                line: line(at),
                from: from.to_string(),
                to: to.to_string(),
            });
        }
    }
    // Literals: true/false, and small integers (n → n + 1).
    let b = code.as_bytes();
    let mut i = lo;
    while i < hi {
        if is_ident_byte(b[i]) && (i == 0 || !is_ident_byte(b[i - 1])) {
            let mut e = i;
            while e < hi && is_ident_byte(b[e]) {
                e += 1;
            }
            let word = &code[i..e];
            if !inside_skip(i) {
                if word == "true" || word == "false" {
                    let to = if word == "true" { "false" } else { "true" };
                    out.push(Mutant {
                        at: i,
                        line: line(i),
                        from: word.into(),
                        to: to.into(),
                    });
                } else if word.chars().all(|c| c.is_ascii_digit()) && word.len() < 10 {
                    let n: u64 = word.parse().unwrap_or(0);
                    out.push(Mutant {
                        at: i,
                        line: line(i),
                        from: word.into(),
                        to: (n + 1).to_string(),
                    });
                }
            }
            i = e;
        } else {
            i += 1;
        }
    }
    out.sort_by_key(|m| m.at);
    out
}

fn ghost_ranges(code: &str, lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for kw in ["prove!", "ghost"] {
        let mut i = lo;
        while let Some(off) = code[i..hi].find(kw) {
            let at = i + off;
            if let Some(open_rel) = code[at..hi].find('{') {
                let open = at + open_rel;
                if let Some(close) = source::matching(code, open) {
                    out.push((at, close + 1));
                    i = close + 1;
                    continue;
                }
            }
            i = at + kw.len();
        }
    }
    out
}

pub fn apply(src: &str, m: &Mutant) -> String {
    let mut s = String::with_capacity(src.len() + 4);
    s.push_str(&src[..m.at]);
    s.push_str(&m.to);
    s.push_str(&src[m.at + m.from.len()..]);
    s
}

/// Spread `max` picks evenly over the sites, so every part of the body is tried.
pub fn sample(all: Vec<Mutant>, max: usize) -> Vec<Mutant> {
    if all.len() <= max {
        return all;
    }
    let step = all.len() as f64 / max as f64;
    (0..max)
        .map(|k| all[(k as f64 * step) as usize].clone())
        .collect()
}

/// Puts the original port back however the run ends.
struct Restore {
    path: PathBuf,
    text: String,
}

impl Drop for Restore {
    fn drop(&mut self) {
        let _ = std::fs::write(&self.path, &self.text);
    }
}

#[derive(Serialize)]
struct Outcome {
    mutant: Mutant,
    /// None: the mutant doesn't compile, so it says nothing.
    cases: Option<bool>,
    proof: Option<bool>,
}

pub fn run(project: &Project, runner: &PortRunner, max: usize, proofs: bool) -> Result<Report> {
    let root = project.port_root()?;
    let original = std::fs::read_to_string(&root)?;
    let all = mutants(&original, &project.manifest.unit);
    let total_sites = all.len();
    let picked = sample(all, max);
    let sig = project.sig()?;
    let recs = check::load_cases(project)?;
    let level = project.manifest.level;
    let check_proofs = proofs && runners::rattle_available(project);
    std::fs::write(project.state().join("mutate-backup"), &original)?;
    let _restore = Restore {
        path: root.clone(),
        text: original.clone(),
    };
    let mut results = Vec::new();
    for m in &picked {
        std::fs::write(&root, apply(&original, m))?;
        let cases = match runners::port(project, runner) {
            Ok(h) => {
                let cs: Vec<Case> = recs
                    .iter()
                    .map(|r| Case {
                        id: r.id,
                        args: &r.args,
                    })
                    .collect();
                let got = runner::run(&h, &sig, &cs)?;
                Some(recs.iter().any(|r| {
                    let g = got
                        .get(&r.id)
                        .cloned()
                        .unwrap_or(runner::Outcome::Timeout("none".into()));
                    check::compare(&sig, level, &r.expect, &g) == Verdict::Mismatch
                }))
            }
            Err(_) => None,
        };
        let proof = if check_proofs {
            let st = Command::new("bazel")
                .args(["build", "//:port"])
                .current_dir(&project.dir)
                .output()
                .context("running bazel")?;
            Some(!st.status.success())
        } else {
            None
        };
        results.push(Outcome {
            mutant: m.clone(),
            cases,
            proof,
        });
    }
    drop(_restore);

    let mut text = String::new();
    let _ = writeln!(
        text,
        "Planted {} of {} possible mutants in `{}` ({}).",
        picked.len(),
        total_sites,
        project.manifest.unit,
        runner.label()
    );
    let mut survivors = 0;
    for r in &results {
        let c = match r.cases {
            Some(true) => "caught by cases",
            Some(false) => "missed by cases",
            None => "doesn't compile",
        };
        let p = match r.proof {
            Some(true) => ", refused by the proof",
            Some(false) => ", STILL PROVES",
            None => "",
        };
        let survived = match (level, r.proof, r.cases) {
            (Level::Correct, Some(proved_wrong), _) => !proved_wrong,
            (_, _, Some(caught)) => !caught,
            _ => false,
        };
        if survived {
            survivors += 1;
        }
        let _ = writeln!(
            text,
            "{} line {}: `{}` → `{}`: {c}{p}",
            if survived { "SURVIVED" } else { "killed  " },
            r.mutant.line,
            r.mutant.from.trim(),
            r.mutant.to.trim()
        );
    }
    if survivors > 0 {
        text.push_str("\nFor each survivor, decide whether it is equivalent to the port (some swaps are, like `<` and `<=` where both sides are never equal). If it isn't:\n");
        if check_proofs && level == Level::Correct {
            text.push_str("- STILL PROVES means the contract lets this wrong body through: strengthen the ensures or the spec (and ask the user to relock).\n");
        }
        text.push_str("- missed by cases means the recording never tells the two apart: record with --inputs that reach this line.\n");
        if let Some(h) = crate::program::args_hint(project) {
            let _ = writeln!(text, "- {h}");
        }
    }
    if proofs && !check_proofs {
        text.push_str("\nProofs weren't checked: Rattle's toolchain isn't available here.\n");
    }
    Ok(Report {
        ok: survivors == 0,
        json: json!({"sites": total_sites, "planted": picked.len(), "survivors": survivors, "results": results}),
        text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_sites_outside_ghost_code() {
        let src = "#[total]\npub fn max(x: u8, y: u8) -> u8\n    ensures { result ≡ specs.larger x y }\n{\n    prove! { x + y < 600 };\n    let s = \" < \";\n    if x < y { y } else { x }\n}\n";
        let ms = mutants(src, "max");
        assert_eq!(ms.len(), 1, "{ms:?}");
        assert_eq!(ms[0].from, " < ");
        let mutated = apply(src, &ms[0]);
        assert!(mutated.contains("if x <= y"));
        assert!(mutated.contains("prove! { x + y < 600 }"));
    }

    #[test]
    fn swaps_methods_of_the_same_type() {
        let src = "pub fn left(c: &C) -> u32 {\n    c.limit.saturating_sub(c.count).min(9)\n}\n";
        let ms = mutants(src, "left");
        let tos: Vec<&str> = ms.iter().map(|m| m.to.as_str()).collect();
        assert_eq!(tos, vec![".saturating_add(", ".max(", "10"], "{ms:?}");
        assert!(apply(src, &ms[0]).contains("c.limit.saturating_add(c.count)"));
    }

    #[test]
    fn samples_evenly() {
        let ms: Vec<Mutant> = (0..10)
            .map(|i| Mutant {
                at: i,
                line: 1,
                from: "a".into(),
                to: "b".into(),
            })
            .collect();
        let s = sample(ms, 3);
        assert_eq!(s.iter().map(|m| m.at).collect::<Vec<_>>(), vec![0, 3, 6]);
    }
}
