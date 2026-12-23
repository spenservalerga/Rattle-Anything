//! `mutate`: plant small bugs in the port and check that something catches each one.
//!
//! The `rattle` skill's warning is the reason: "A contract can be too weak and still prove." A
//! mutant that the recorded cases miss means the cases are thin. A mutant that still proves
//! means the contract lets a wrong program through.

use crate::check::{self, Report, Verdict};
use crate::lint;
use crate::project::{Level, Project};
use crate::runner::Outcome;
use crate::runners::{self, PortRunner};
use crate::source::{self, is_ident_byte, mask};
use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::json;
use std::collections::HashSet;
use std::fmt::Write;

#[derive(Clone, Debug, Serialize)]
pub struct Mutant {
    /// The function it is in: the unit, or one that the unit calls.
    pub function: String,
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

/// Mutation sites in `unit` and in the free functions of the same file that it calls, directly or not:
/// a unit may leave all of its work to them.
pub fn mutants(src: &str, unit: &str) -> Vec<Mutant> {
    let code = mask(src);
    let mut names = vec![unit.to_string()];
    let mut starts = Vec::new();
    let mut out = Vec::new();
    let mut k = 0;
    while k < names.len() {
        let name = names[k].clone();
        k += 1;
        let Ok(f) = source::find_unit(src, &name) else {
            continue;
        };
        if starts.contains(&f.fn_start) {
            continue;
        }
        starts.push(f.fn_start);
        let (lo, hi) = (f.body_open + 1, f.body_close);
        out.extend(sites(src, &code, &name, lo, hi));
        names.extend(calls(&code, lo, hi));
    }
    out.sort_by_key(|m| m.at);
    out
}

/// The free functions that the code from `lo` to `hi` calls as `f(..)`, without those of other modules
/// and methods.
fn calls(code: &str, lo: usize, hi: usize) -> Vec<String> {
    let b = code.as_bytes();
    let mut out = Vec::new();
    for open in (lo..hi).filter(|i| b[*i] == b'(') {
        let mut start = open;
        while start > lo && is_ident_byte(b[start - 1]) {
            start -= 1;
        }
        if start < open && !code[lo..start].ends_with(['.', ':']) {
            out.push(code[start..open].to_string());
        }
    }
    out
}

/// Mutation sites from `lo` to `hi`, outside strings, comments, `prove!` and `ghost` blocks.
fn sites(src: &str, code: &str, function: &str, lo: usize, hi: usize) -> Vec<Mutant> {
    let skip = ghost_ranges(code, lo, hi);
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
                function: function.into(),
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
                        function: function.into(),
                        at: i,
                        line: line(i),
                        from: word.into(),
                        to: to.into(),
                    });
                } else if word.chars().all(|c| c.is_ascii_digit()) && word.len() < 10 {
                    let n: u64 = word.parse().unwrap_or(0);
                    out.push(Mutant {
                        function: function.into(),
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
struct Tried {
    mutant: Mutant,
    /// None: the mutant doesn't compile, so it says nothing.
    cases: Option<bool>,
    proof: Option<bool>,
    /// What stopped a build that failed for another reason than the mutant, such as a full disk.
    /// Nothing is known about such a mutant.
    trouble: Option<String>,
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
    let mut recs = check::load_cases(project)?;
    // One that the original gave no answer to tells nothing, and might take a mutant as long.
    recs.retain(|r| !matches!(r.expect, Outcome::Timeout(_)));
    let answered: HashSet<u64> = recs
        .iter()
        .filter(|r| matches!(r.expect, Outcome::Ok(_)))
        .map(|r| r.id)
        .collect();
    let level = project.manifest.level;
    let check_proofs = proofs && runners::rattle_available(project);
    let fixed = result_fixed(&original, &project.manifest.unit, &sig);
    let copy = Copy::new(project)?;
    let root = copy.project.port_root()?;
    let mut results = Vec::new();
    for (k, m) in picked.iter().enumerate() {
        let start = std::time::Instant::now();
        std::fs::write(&root, apply(&original, m))?;
        let mut trouble = None;
        let mut cases = match runners::port(&copy.project, runner) {
            Ok(mut h) => {
                h.must_answer = answered.clone();
                if !matches!(runner, PortRunner::Cmd(_)) {
                    h = h.with_little_memory();
                }
                let got = check::run_port(&copy.project, &h, &sig, &recs)?;
                Some(recs.iter().any(|r| {
                    got.get(&r.id).is_some_and(|g| {
                        check::compare(&sig, level, &r.expect, g) == Verdict::Mismatch
                    })
                }))
            }
            Err(e) => {
                let log = format!("{e:#}");
                if !runners::blames_the_source(&log) {
                    trouble = Some(crate::runner::tail(&log, 5));
                }
                None
            }
        };
        // One that doesn't compile can't prove either, which says nothing about the contract.
        let proof = if check_proofs && cases.is_some() {
            let dir = &copy.project.dir;
            let (proves, log) = runners::bazel_build(dir, &runners::port_label(dir))?;
            if !proves && !runners::blames_the_source(&log) {
                trouble = Some(crate::runner::tail(&log, 5));
                cases = None;
                None
            } else {
                Some(!proves)
            }
        } else {
            None
        };
        // As it goes, since each may take a proof's time and a run that is stopped prints no report.
        eprintln!(
            "{} of {}, {}s: line {}, `{}` → `{}`{}{}",
            k + 1,
            picked.len(),
            start.elapsed().as_secs(),
            m.line,
            m.from.trim(),
            m.to.trim(),
            match cases {
                Some(true) => ", caught by cases",
                Some(false) => ", missed by cases",
                None if trouble.is_some() => ", not tested: the build broke",
                None => ", doesn't compile",
            },
            match proof {
                Some(true) => ", refused by the proof",
                Some(false) => ", still proves",
                None => "",
            }
        );
        results.push(Tried {
            mutant: m.clone(),
            cases,
            proof,
            trouble,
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
    if picked.is_empty() {
        text.push_str("There was no operator or number to change in it or in what it calls in src/lib.rt, so this says nothing about the cases or the contract.\n");
    }
    let mut survivors = 0;
    let mut equivalent = 0;
    let broken = results.iter().filter(|r| r.trouble.is_some()).count();
    let invalid = results.iter().filter(|r| r.cases.is_none()).count() - broken;
    for r in &results {
        let c = match r.cases {
            Some(true) => "caught by cases",
            Some(false) => "missed by cases",
            None if r.trouble.is_some() => "the build broke",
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
            "{} line {}{}: `{}` → `{}`: {c}{p}",
            if same {
                "same    "
            } else if survived {
                "SURVIVED"
            } else if r.trouble.is_some() {
                "UNTESTED"
            } else if r.cases.is_none() {
                "invalid "
            } else {
                "killed  "
            },
            r.mutant.line,
            if r.mutant.function == project.manifest.unit {
                String::new()
            } else {
                format!(" in `{}`", r.mutant.function)
            },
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
    if let Some(why) = results.iter().rev().find_map(|r| r.trouble.as_ref()) {
        let _ = writeln!(
            text,
            "\n{broken} marked `UNTESTED`: the build broke with no error in the source, so this says nothing about them. Fix what stopped it and run this again. The last said:\n{why}"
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
        ok: survivors == 0 && tested && broken == 0,
        json: json!({"sites": total_sites, "planted": picked.len(), "survivors": survivors, "equivalent": equivalent, "invalid": invalid, "untested": broken, "results": results}),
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
    fn follows_calls_in_the_same_file() {
        let src = "mod life;\n\nfn far(x: u32) -> u32 {\n    if x < 7 { far(x) } else { x }\n}\n\nfn unused(x: u32) -> u32 {\n    x + x\n}\n\nfn near(x: u32) -> u32 {\n    far(x) * x\n}\n\npub fn all(x: u32) -> u32 {\n    life::unused(near(x))\n}\n";
        let ms = mutants(src, "all");
        let at: Vec<(&str, &str)> = ms
            .iter()
            .map(|m| (m.function.as_str(), m.from.as_str()))
            .collect();
        assert_eq!(at, vec![("far", " < "), ("far", "7"), ("near", " * ")]);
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
                function: "f".into(),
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
