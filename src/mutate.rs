//! `mutate`: plant small bugs in the port and check that something catches each one.
//!
//! The `rattle` skill's warning is the reason: "A contract can be too weak and still prove." A
//! mutant that the recorded cases miss means the cases are thin. A mutant that still proves
//! means the contract lets a wrong program through.

use crate::check::{self, Report, Verdict};
use crate::goals;
use crate::lint;
use crate::project::{Level, Project};
use crate::runner::Outcome;
use crate::runners::{self, PortRunner};
use crate::source::{self, is_ident_byte, mask};
use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::json;
use std::cell::Cell;
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write;
use std::path::Path;

#[derive(Clone, Debug, Serialize)]
pub struct Mutant {
    pub file: String,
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

#[derive(Default, Serialize)]
struct Coverage {
    sites: usize,
    sampled: usize,
    compiled: usize,
    caught_by_cases: usize,
    refused_by_proof: usize,
}

struct Tree {
    sources: BTreeMap<String, String>,
    coverage: BTreeMap<String, Coverage>,
    mutations: Vec<Mutant>,
}

// Follow ordinary module declarations only. A name from source never becomes a path
// until every component has been checked. Nothing outside src can be selected.
fn module_file(dir: &Path, module: &[String], root: &str) -> Option<String> {
    if module.is_empty() {
        return Some(root.to_string());
    }
    let mut current = root.to_string();
    let mut prefix = String::from("src");
    for part in module {
        if part.is_empty() || !part.bytes().all(is_ident_byte) {
            return None;
        }
        let code = mask(&std::fs::read_to_string(dir.join(&current)).ok()?);
        let declared = code.split(';').any(|s| {
            let mut words = s.split_whitespace().rev();
            words.next() == Some(part.as_str()) && words.next() == Some("mod")
        });
        if !declared {
            return None;
        }
        prefix.push('/');
        prefix.push_str(part);
        if dir.join(&prefix).is_symlink() {
            return None;
        }
        let choices = [
            format!("{prefix}.rt"),
            format!("{prefix}.rs"),
            format!("{prefix}/mod.rt"),
            format!("{prefix}/mod.rs"),
        ];
        let mut matches = choices
            .into_iter()
            .filter(|file| dir.join(file).symlink_metadata().is_ok_and(|m| m.is_file()));
        current = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
    }
    Some(current)
}

fn walk(dir: &Path, root: &str, original: &str, units: &[String]) -> Result<Tree> {
    let mut tree = Tree {
        sources: BTreeMap::from([(root.to_owned(), original.to_owned())]),
        coverage: BTreeMap::new(),
        mutations: vec![],
    };
    let mut queue: Vec<_> = units
        .iter()
        .map(|name| (Vec::<String>::new(), name.clone()))
        .collect();
    let mut visited = HashSet::new();
    let mut files = BTreeMap::new();
    while let Some((module, name)) = queue.pop() {
        if !visited.insert((module.clone(), name.clone())) {
            continue;
        }
        let Some(file) = files
            .entry(module.clone())
            .or_insert_with(|| module_file(dir, &module, root))
            .clone()
        else {
            continue;
        };
        if !tree.sources.contains_key(&file) {
            tree.sources
                .insert(file.clone(), std::fs::read_to_string(dir.join(&file))?);
        }
        let src = &tree.sources[&file];
        let Ok(f) = source::find_unit(src, &name) else {
            continue;
        };
        let code = mask(src);
        let (lo, hi) = (f.body_open + 1, f.body_close);
        let mut changes = sites(src, &code, &name, lo, hi);
        for m in &mut changes {
            m.file = file.clone();
        }
        tree.coverage.entry(file).or_default().sites += changes.len();
        tree.mutations.extend(changes);
        for call in calls(&code, lo, hi) {
            let mut path = module.clone();
            let mut parts: Vec<_> = call.split("::").collect();
            let Some(target) = parts.pop() else { continue };
            for part in parts {
                match part {
                    "self" => {}
                    "crate" => path.clear(),
                    "super" => {
                        path.pop();
                    }
                    child => path.push(child.to_owned()),
                }
            }
            queue.push((path, target.to_owned()));
        }
    }
    tree.mutations
        .sort_by(|a, b| (&a.file, a.at).cmp(&(&b.file, b.at)));
    Ok(tree)
}

#[cfg(test)]
fn mutants(src: &str, units: &[String]) -> Vec<Mutant> {
    walk(Path::new("."), "src/lib.rt", src, units)
        .unwrap()
        .mutations
}

/// Direct calls, including ordinary qualified paths. Skip method dispatch and proof-only code.
fn calls(code: &str, lo: usize, hi: usize) -> Vec<String> {
    let b = code.as_bytes();
    let mut out = Vec::new();
    let skip = ghost_ranges(code, lo, hi);
    for open in (lo..hi).filter(|i| b[*i] == b'(') {
        if skip.iter().any(|&(a, z)| a <= open && open < z) {
            continue;
        }
        let mut end = open;
        while end > lo && b[end - 1].is_ascii_whitespace() {
            end -= 1
        }
        let mut start = end;
        while start > lo && (is_ident_byte(b[start - 1]) || b[start - 1] == b':') {
            start -= 1;
        }
        let call = &code[start..end];
        if !call.is_empty() && !call.starts_with(':') && !code[lo..start].trim_end().ends_with('.')
        {
            out.push(call.to_owned());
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
                file: String::new(),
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
                        file: String::new(),
                        function: function.into(),
                        at: i,
                        line: line(i),
                        from: word.into(),
                        to: to.into(),
                    });
                } else if word.chars().all(|c| c.is_ascii_digit()) && word.len() < 10 {
                    let n: u64 = word.parse().unwrap_or(0);
                    out.push(Mutant {
                        file: String::new(),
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

/// Whether the port's proof holds, and the log. Only a build can say yes. With `quick`, a quick look may say no.
fn prove(project: &Project, quick: bool) -> Result<(bool, String)> {
    if quick {
        let (passes, log) = goals::trial(project)?;
        if !passes && runners::blames_the_source(&log) {
            return Ok((false, log));
        }
    }
    runners::bazel_build(&project.dir, &runners::port_label(&project.dir))
}

/// `looks` says whether Rattle's quick look passes on the port as it is, once that is known: it is the same for each of
/// the port's functions.
pub fn run(
    project: &Project,
    runner: &PortRunner,
    max: usize,
    proofs: bool,
    looks: &Cell<Option<bool>>,
    focus: Option<&str>,
) -> Result<Report> {
    let root = project.port_root()?;
    let original = std::fs::read_to_string(&root)?;
    let names: Vec<String> = project
        .sig()?
        .functions()
        .into_iter()
        .map(|f| f.name)
        .collect();
    let entry = root
        .strip_prefix(&project.dir)?
        .to_string_lossy()
        .replace('\\', "/");
    let Tree {
        sources,
        mut coverage,
        mutations: mut all,
    } = walk(&project.dir, &entry, &original, &names)?;
    if let Some(path) = focus {
        anyhow::ensure!(
            coverage.contains_key(path),
            "no reachable function in {path}"
        );
        all.retain(|m| m.file == path);
        coverage.retain(|file, _| file == path);
    }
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
    let fixed = crate::strength::result_fixed(&original, &project.manifest.unit, &sig);
    let copy = Copy::new(project)?;

    // Rattle's quick look keeps what hasn't changed, so it can refuse a mutant in a second where a build takes as long
    // as the whole proof. It has to pass on the port itself, or its no would say nothing.
    let quick = check_proofs
        && !picked.is_empty()
        && match looks.get() {
            Some(quick) => quick,
            None => {
                let (passes, _) = goals::trial(&copy.project)?;
                looks.set(Some(passes));
                passes
            }
        };
    let mut results = Vec::new();
    for (k, m) in picked.iter().enumerate() {
        let start = std::time::Instant::now();
        let path = copy.project.dir.join(&m.file);
        let clean = &sources[&m.file];
        std::fs::write(&path, apply(clean, m))?;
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
            let (proves, log) = prove(&copy.project, quick)?;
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
        std::fs::write(&path, clean)?;
        let count = coverage.get_mut(&m.file).context("missing source file")?;
        count.sampled += 1;
        count.compiled += usize::from(cases.is_some());
        count.caught_by_cases += usize::from(cases == Some(true));
        count.refused_by_proof += usize::from(proof == Some(true));
        // As it goes, since each may take a proof's time and a run that is stopped prints no report.
        eprintln!(
            "{} of {}, {}s: {} line {}, `{}` → `{}`{}{}",
            k + 1,
            picked.len(),
            start.elapsed().as_secs(),
            m.file,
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
    for (file, c) in &coverage {
        writeln!(
            text,
            "{file}  {} sites, {} sampled, {} compiled, {} caught by cases, {} refused by proofs",
            c.sites, c.sampled, c.compiled, c.caught_by_cases, c.refused_by_proof
        )?;
    }
    if picked.is_empty() {
        text.push_str("There was no operator or number to change in it or in what it calls in the selected sources, so this says nothing about the cases or the contract.\n");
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
            "{} {} line {}{}: `{}` → `{}`: {c}{p}",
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
            r.mutant.file,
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
        json: json!({"files":coverage,"sites": total_sites, "planted": picked.len(), "survivors": survivors, "equivalent": equivalent, "invalid": invalid, "untested": broken, "results": results}),
        text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_sites_outside_ghost_code() {
        let src = "#[total]\npub fn max(x: u8, y: u8) -> u8\n    ensures { result ≡ specs.larger x y }\n{\n    prove! { x + y < 600 };\n    let s = \" < \";\n    if x < y { y } else { x }\n}\n";
        let ms = mutants(src, &["max".into()]);
        assert_eq!(ms.len(), 1, "{ms:?}");
        assert_eq!(ms[0].from, " < ");
        let mutated = apply(src, &ms[0]);
        assert!(mutated.contains("if x <= y"));
        assert!(mutated.contains("prove! { x + y < 600 }"));
    }

    #[test]
    fn follows_calls_in_the_same_file() {
        let src = "mod life;\n\nfn far(x: u32) -> u32 {\n    if x < 7 { far(x) } else { x }\n}\n\nfn unused(x: u32) -> u32 {\n    x + x\n}\n\nfn near(x: u32) -> u32 {\n    far(x) * x\n}\n\npub fn all(x: u32) -> u32 {\n    life::unused(near(x))\n}\n";
        let ms = mutants(src, &["all".into()]);
        let at: Vec<(&str, &str)> = ms
            .iter()
            .map(|m| (m.function.as_str(), m.from.as_str()))
            .collect();
        assert_eq!(at, vec![("far", " < "), ("far", "7"), ("near", " * ")]);
    }

    #[test]
    fn swaps_methods_of_the_same_type() {
        let src = "pub fn left(c: &C) -> u32 {\n    c.limit.saturating_sub(c.count).min(9)\n}\n";
        let ms = mutants(src, &["left".into()]);
        let tos: Vec<&str> = ms.iter().map(|m| m.to.as_str()).collect();
        assert_eq!(tos, vec![".saturating_add(", ".max(", "10"], "{ms:?}");
        assert!(apply(src, &ms[0]).contains("c.limit.saturating_add(c.count)"));
    }

    #[test]
    fn follows_only_direct_reachable_module_calls() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        std::fs::create_dir_all(src.join("math")).unwrap();
        let original = r#"mod math;
mod unused;
pub fn root(x:u8)->u8 {
    // unused::trap(x)
    math::pick(x)
}
fn local(x:u8)->u8 { x + 1 }
"#;
        std::fs::write(src.join("lib.rs"), original).unwrap();
        std::fs::write(
            src.join("math.rt"),
            "mod nested;\npub fn pick(x:u8)->u8 { nested::test(x) }\nfn decoy()->u8 { 9 }",
        )
        .unwrap();
        std::fs::write(
            src.join("math/nested.rs"),
            "pub fn test(x:u8)->u8 { crate::local(x) + 2 }",
        )
        .unwrap();
        std::fs::write(src.join("unused.rt"), "pub fn trap(x:u8)->u8 { x - 3 }").unwrap();
        let tree = walk(dir.path(), "src/lib.rs", original, &["root".into()]).unwrap();
        assert_eq!(tree.coverage.len(), 3);
        assert_eq!(tree.coverage["src/math.rt"].sites, 0);
        assert_eq!(tree.coverage["src/math/nested.rs"].sites, 2);
        assert_eq!(tree.coverage["src/lib.rs"].sites, 2);
        assert_eq!(tree.mutations.len(), 4);
        assert!(
            tree.mutations
                .iter()
                .all(|m| ["test", "local"].contains(&m.function.as_str()))
        );
        for m in tree.mutations {
            let body = &tree.sources[&m.file];
            assert_ne!(apply(body, &m), *body);
        }
    }

    #[test]
    fn cyclic_module_calls_terminate_and_ambiguity_is_skipped() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("src");
        std::fs::create_dir(&src).unwrap();
        let root = "mod a;\nfn start()->u8 { self::a::run() + 2 }";
        std::fs::write(src.join("lib.rt"), root).unwrap();
        std::fs::write(src.join("a.rs"), "fn run()->u8 { super::start() + 1 }").unwrap();
        let walk_once = || walk(d.path(), "src/lib.rt", root, &["start".into()]).unwrap();
        assert_eq!(walk_once().mutations.len(), 4);
        std::fs::write(src.join("a.rt"), "fn run()->u8 { 8 }").unwrap();
        assert_eq!(walk_once().mutations.len(), 2);
    }

    #[test]
    fn samples_evenly() {
        let ms: Vec<Mutant> = (0..10)
            .map(|i| Mutant {
                file: String::new(),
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
