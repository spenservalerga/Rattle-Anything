//! `mutate`: plant small bugs in the port and check that something catches each one.
//!
//! The `rattle` skill's warning is the reason: "A contract can be too weak and still prove." A
//! mutant that the recorded cases miss means the cases are thin. A mutant that still proves
//! means the contract lets a wrong program through.

use crate::check::{self, Report, Verdict};
use crate::lint;
use crate::project::{Level, Project};
use crate::runner;
use crate::runners::{self, PortRunner};
use crate::source::{self, is_ident_byte, mask};
use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::json;
use std::fmt::Write;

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
    let Some(f) = source::find_unit(src, unit).ok() else {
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

/// A copy of the project's crate and harness to plant mutants in, so that a run that is killed
/// never leaves a bug in the port. It is a Bazel package of the same workspace, which builds
/// as the port does without a second copy of what Bazel keeps.
struct Copy {
    project: Project,
}

impl Copy {
    fn new(project: &Project) -> Result<Copy> {
        let dir = project.state().join("mutate");
        if dir.exists() {
            // Left by a run that was killed.
            std::fs::remove_dir_all(&dir).with_context(|| format!("clearing {}", dir.display()))?;
        }
        for sub in ["src", "specs", "lemmas", "proofs", "harness"] {
            for from in lint::files_under(&project.dir.join(sub)) {
                let to = dir.join(from.strip_prefix(&project.dir)?);
                std::fs::create_dir_all(to.parent().context("a file's folder")?)?;
                std::fs::copy(&from, &to).with_context(|| format!("copying {}", from.display()))?;
            }
        }
        for name in ["BUILD.bazel", "harness/BUILD.bazel"] {
            if let Ok(text) = std::fs::read_to_string(project.dir.join(name)) {
                let label = format!("\"{}\"", runners::port_label(&dir));
                std::fs::write(dir.join(name), text.replace("\"//:port\"", &label))?;
            }
        }
        let mut copy = project.clone();
        copy.dir = dir;
        Ok(Copy { project: copy })
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.project.dir);
    }
}

#[derive(Serialize)]
struct Outcome {
    mutant: Mutant,
    /// None: the mutant doesn't compile, so it says nothing.
    cases: Option<bool>,
    proof: Option<bool>,
}

/// Whether the unit's contract decides its result: it is `#[total]`, has no `&mut` parameter,
/// and an `ensures` says `result ≡ ..` of something that doesn't name `result`.
fn result_fixed(src: &str, unit: &str, sig: &crate::sig::Signature) -> bool {
    let Some(f) = source::find_unit(src, unit).ok() else {
        return false;
    };
    f.has_attr("total")
        && sig.mutables().is_empty()
        && f.clauses.iter().any(|c| {
            c.keyword == "ensures"
                && c.body
                    .trim()
                    .strip_prefix("result ≡")
                    .is_some_and(|rest| source::find_word(rest, "result", 0).is_none())
        })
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
    let fixed = result_fixed(&original, &project.manifest.unit, &sig);
    let copy = Copy::new(project)?;
    let root = copy.project.port_root()?;
    let mut results = Vec::new();
    for m in &picked {
        std::fs::write(&root, apply(&original, m))?;
        let cases = match runners::port(&copy.project, runner) {
            Ok(h) => {
                let got = check::run_port(&copy.project, &h, &sig, &recs)?;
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
        // One that doesn't compile can't prove either, which says nothing about the contract.
        let proof = if check_proofs && cases.is_some() {
            let dir = &copy.project.dir;
            Some(!runners::bazel_build(dir, &runners::port_label(dir))?.0)
        } else {
            None
        };
        results.push(Outcome {
            mutant: m.clone(),
            cases,
            proof,
        });
    }
    drop(copy);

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
    let mut equivalent = 0;
    let invalid = results.iter().filter(|r| r.cases.is_none()).count();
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
        // A total function whose contract fixes its result, and that changes nothing else,
        // computes the same function after any change that still proves.
        let same = survived && fixed && r.proof == Some(false);
        if same {
            equivalent += 1;
        } else if survived {
            survivors += 1;
        }
        let _ = writeln!(
            text,
            "{} line {}: `{}` → `{}`: {c}{p}",
            if same {
                "same    "
            } else if survived {
                "SURVIVED"
            } else if r.cases.is_none() {
                "invalid "
            } else {
                "killed  "
            },
            r.mutant.line,
            r.mutant.from.trim(),
            r.mutant.to.trim()
        );
    }
    if invalid > 0 {
        let _ = writeln!(
            text,
            "\n{invalid} marked `invalid` don't compile, so they test nothing."
        );
    }
    let tested = picked.is_empty() || invalid < results.len();
    if !tested {
        text.push_str("No mutant was tested. If the port itself builds (`rattle-anything diff`), plant more with --max.\n");
    }
    if equivalent > 0 {
        let _ = writeln!(
            text,
            "\n{equivalent} marked `same` still prove the contract, whose `ensures {{ result ≡ .. }}` fixes what a total function returns: they compute the same function on every input its `requires` allows, so no case or spec can tell them apart."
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
        ok: survivors == 0 && tested,
        json: json!({"sites": total_sites, "planted": picked.len(), "survivors": survivors, "equivalent": equivalent, "invalid": invalid, "results": results}),
        text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_contract_that_fixes_the_result() {
        let src = "#[total]\npub fn f(x: i32) -> bool\n    ensures { result ≡ specs.f x }\n{\n    x > 0\n}\n\n#[total]\npub fn g(x: i32) -> bool\n    ensures { leb_ℤ (pos 0) x → result ≡ true }\n{\n    x >= 0\n}\n\n#[never_panics]\npub fn h(x: i32) -> bool\n    ensures { result ≡ specs.h x }\n{\n    x > 0\n}\n";
        let sig =
            |n: &str| crate::sig::Signature::parse(&format!("fn {n}(x: i32) -> bool")).unwrap();
        assert!(result_fixed(src, "f", &sig("f")));
        assert!(
            !result_fixed(src, "g", &sig("g")),
            "an implication leaves it open"
        );
        assert!(!result_fixed(src, "h", &sig("h")), "not total");
        let m = crate::sig::Signature::parse("fn f(x: &mut i32) -> bool").unwrap();
        assert!(
            !result_fixed(src, "f", &m),
            "a &mut parameter can change unseen"
        );
    }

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
