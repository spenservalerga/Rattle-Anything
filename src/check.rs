//! `record`, `diff` and held-out checks: ground truth from the original, compared with the port.

use crate::inputs::{self, Options};
use crate::program::Shape;
use crate::project::{Level, Project};
use crate::reach::{Explorer, Map, News, Reach};
use crate::runner::{self, Case, Harness, Outcome};
use crate::runners::{self, PortRunner};
use crate::sig::Signature;
use crate::wire;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::io::BufRead;
use std::path::Path;
use std::time::{Duration, Instant};

/// What a command produced: text for a person, JSON for tools, and whether it passed.
pub struct Report {
    pub text: String,
    pub ok: bool,
    pub json: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CaseRec {
    pub id: u64,
    pub args: Vec<Value>,
    pub expect: Outcome,
    /// given, generated, found (it reaches what no generated one does), fresh or perturbed
    pub source: String,
}

/// How inputs are drawn for a unit: no NaN above L0, and the integers its original's source
/// names among the edges.
pub fn gen_options(project: &Project) -> Options {
    let source = project
        .original_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default();
    let single = matches!(project.manifest.original.lang.as_str(), "rust" | "go" | "c");
    Options {
        allow_nan: project.manifest.level == Level::Safe,
        consts: inputs::source_ints(&source),
        words: inputs::source_words(&source, single),
        ..Options::default()
    }
}

/// Runs `f` on each unit's view (or the one named), and joins the reports. With one unit the
/// report is that unit's.
pub fn each_unit(
    project: &Project,
    unit: Option<&str>,
    f: impl Fn(&Project) -> Result<Report>,
) -> Result<Report> {
    let views = project.views(unit)?;
    if views.len() == 1 {
        return f(&views[0]);
    }
    let mut text = String::new();
    let mut ok = true;
    let mut json = serde_json::Map::new();
    for v in &views {
        let r = f(v)?;
        let _ = writeln!(text, "== {}", v.manifest.unit);
        text.push_str(&r.text);
        text.push('\n');
        ok &= r.ok;
        json.insert(v.manifest.unit.clone(), r.json);
    }
    Ok(Report {
        text,
        ok,
        json: json!({"units": json}),
    })
}

/// Inputs from a JSONL file: one JSON array of arguments for each line. A program's bytes may be
/// given as text.
pub fn given_inputs(sig: &Signature, program: bool, file: &Path) -> Result<Vec<Vec<Value>>> {
    let mut all = Vec::new();
    for (n, line) in std::io::BufReader::new(std::fs::File::open(file)?)
        .lines()
        .enumerate()
    {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let v: Value = serde_json::from_str(&line)
            .with_context(|| format!("{}:{}: not JSON", file.display(), n + 1))?;
        let args = v
            .as_array()
            .with_context(|| {
                format!(
                    "{}:{}: each line is a JSON array of arguments",
                    file.display(),
                    n + 1
                )
            })?
            .clone();
        let args = if program {
            crate::program::as_given(Shape::of(sig), args)
        } else {
            args
        };
        if args.len() != sig.params.len() {
            bail!(
                "{}:{}: {} arguments, but {} takes {}",
                file.display(),
                n + 1,
                args.len(),
                sig.name,
                sig.params.len()
            );
        }
        for (p, a) in sig.params.iter().zip(&args) {
            wire::encode(&p.ty, a)
                .with_context(|| format!("{}:{}: argument `{}`", file.display(), n + 1, p.name))?;
        }
        all.push(args);
    }
    Ok(all)
}

/// Looks for inputs that reach lines of the original that none of these does. It gives those, and what all
/// of them reach. None where the original doesn't say which lines run.
///
/// Where there are any, up to `most_found` inputs in all: the rest got to known lines by other ways.
fn further(
    project: &Project,
    known: &[Vec<Value>],
    most_found: usize,
    seed: u64,
) -> Option<(Vec<Vec<Value>>, Reach)> {
    /// How many at a time, how many times, how many of those in a row may find nothing, and how long.
    const SEARCH: (usize, usize, usize, Duration) = (250, 40, 8, Duration::from_secs(10));
    if project.is_program() || known.is_empty() {
        return None;
    }
    let sig = project.sig().ok()?;
    // What doesn't build or run here fails again below, where the user sees why.
    let watched = runners::watched(project).ok()?;
    if matches!(watched.map, Map::None) {
        return None;
    }
    let mut harness = watched.harness;
    harness.env.push((runners::FOLLOW.into(), "1".into()));
    (
        harness.case_timeout,
        harness.most_timeouts,
        harness.impatient,
    ) = (Duration::from_secs(2), 3, false);
    let reach = Reach::new(watched.map, project.original_path().as_deref());
    let mut explorer = Explorer::new(&sig, gen_options(project), seed, reach);
    // Which of them were the first to reach some place, and whether each got an answer.
    let look = |all: &[Vec<Value>], explorer: &mut Explorer| -> Option<(Vec<Vec<Value>>, bool)> {
        let cases: Vec<Case> = all
            .iter()
            .enumerate()
            .map(|(i, a)| Case {
                id: i as u64 + 1,
                args: a,
            })
            .collect();
        let (outcomes, mut notes) = runner::run_noting(&harness, &sig, &cases).ok()?;
        let mut first = all.to_vec();
        let mut id = 0;
        first.retain(|args| {
            id += 1;
            explorer.learn(args, &notes.remove(&id).unwrap_or_default()) == News::Place
        });
        let late = |o: &Outcome| matches!(o, Outcome::Timeout(_));
        Some((
            first,
            outcomes.len() == all.len() && !outcomes.values().any(late),
        ))
    };
    let (_, mut answered) = look(known, &mut explorer)?;
    let before = explorer.kept();
    let (size, most, dull, time) = SEARCH;
    let (start, mut quiet) = (Instant::now(), 0);
    let mut found = Vec::new();
    for _ in 0..most {
        if !explorer.reach.told()
            || explorer.reach.missed().is_empty()
            || !answered
            || quiet == dull
            || start.elapsed() > time
        {
            break;
        }
        let next = explorer.next(size);
        let (first, all) = look(&next, &mut explorer)?;
        quiet = if first.is_empty() { quiet + 1 } else { 0 };
        found.extend(first);
        answered = all && !next.is_empty();
    }
    if !found.is_empty() {
        found.truncate(most_found);
        for a in explorer.others(before, most_found - found.len()) {
            if !found.contains(&a) && found.len() < most_found {
                found.push(a);
            }
        }
    }
    Some((found, explorer.reach))
}

/// Records what the original answers to generated inputs and the given ones. With `search`, some of the
/// generated ones make room for inputs that reach lines which none of them does.
pub fn record(
    project: &Project,
    count: usize,
    seed: u64,
    inputs: Option<&Path>,
    search: bool,
) -> Result<Report> {
    let sig = project.sig()?;
    let opts = gen_options(project);
    let mut all: Vec<(Vec<Value>, &str)> = Vec::new();
    if let Some(file) = inputs {
        all.extend(
            given_inputs(&sig, project.is_program(), file)?
                .into_iter()
                .map(|a| (a, "given")),
        );
    }
    let mut generated = if project.is_program() {
        inputs::program_inputs(
            Shape::of(&sig),
            &project.manifest.original.args,
            count,
            seed,
        )
    } else {
        inputs::generate(&sig, count, seed, &opts)
    };
    let given: Vec<Vec<Value>> = all.iter().map(|(a, _)| a.clone()).collect();
    let mut reach = None;
    if let Some((found, r)) = search
        .then(|| {
            let known = [given, generated.clone()].concat();
            further(project, &known, count / 2, seed)
        })
        .flatten()
    {
        // The random ones come last. The edges stay.
        generated.truncate(count - found.len());
        all.extend(found.into_iter().map(|a| (a, "found")));
        reach = Some(r);
    }
    for args in generated {
        all.push((args, "generated"));
    }
    let harness = runners::original(project)?;
    let cases: Vec<Case> = all
        .iter()
        .enumerate()
        .map(|(i, (a, _))| Case {
            id: i as u64 + 1,
            args: a,
        })
        .collect();
    let results = runner::run(&harness, &sig, &cases)?;
    let mut recs = Vec::new();
    for (i, (args, src)) in all.iter().enumerate() {
        let id = i as u64 + 1;
        recs.push(CaseRec {
            id,
            args: args.clone(),
            expect: results
                .get(&id)
                .cloned()
                .unwrap_or(Outcome::Timeout("no answer".into())),
            source: src.to_string(),
        });
    }
    std::fs::create_dir_all(project.state())?;
    save_cases(&project.cases_path(), &recs)?;

    let tally = tally(&recs);
    let mut text = String::new();
    let from = project
        .manifest
        .original
        .path
        .clone()
        .or_else(|| project.manifest.original.cmd.as_ref().map(|c| c.join(" ")))
        .unwrap_or_default();
    let _ = writeln!(
        text,
        "Recorded {} cases of `{}` from the original ({}, {from}).",
        recs.len(),
        sig.name,
        project.manifest.original.lang
    );
    let _ = writeln!(text, "{}", tally.line());
    let _ = writeln!(text, "Saved to {}", project.cases_path().display());
    let file = project.original_path();
    let file = file.as_ref().and_then(|p| p.file_name());
    let file = file.unwrap_or_default().to_string_lossy();
    let missed = reach.as_ref().map(Reach::missed).unwrap_or_default();
    if let Some(r) = reach.and_then(|r| r.text(&file)) {
        let _ = write!(text, "\n{r}");
    }
    if !missed.is_empty() {
        text.push_str(
            "\nThe recording says nothing about those. Add inputs that get there, if there are any: --inputs FILE, one JSON list of arguments per line.\n",
        );
    }
    if let Some(h) = crate::program::args_hint(project) {
        let _ = writeln!(text, "\n{h}");
    }
    if tally.ok == 0 {
        let _ = writeln!(
            text,
            "\nNo case returned a value. Check the signature (`{sig}`): a wrong type makes every call fail. A first failure: {}",
            recs.first()
                .map(|r| r.expect.describe(&sig))
                .unwrap_or_default()
        );
    }
    if let Some((n, answer)) = one_answer(&recs, &sig) {
        let _ = writeln!(
            text,
            "\nThe original gives the same answer, {answer}, on {n} of the {} inputs it answers, so the recording says little about the rest of what it does. Add inputs that reach it: --inputs FILE, one JSON list of arguments per line.",
            tally.ok
        );
    }
    if tally.range > 0 {
        let _ = writeln!(
            text,
            "\n{} results don't fit their Rattle type, such as a Python int past i64 or a JS number that is NaN or has a fraction. A total port can't return them: give it a `requires` that leaves those inputs out, or widen the type with --sig.",
            tally.range
        );
    }
    if tally.timeout > 0 {
        let _ = writeln!(
            text,
            "\nThe original gave no answer in time on {} inputs, so nothing can check the port there. The gate asks the user to accept them; recording smaller inputs with --inputs is better.",
            tally.timeout
        );
    }
    if tally.failed > 0 && project.manifest.level >= Level::PanicFree {
        let _ = writeln!(
            text,
            "\nThe original fails on {} inputs. A port at {} can't panic, so it needs a `requires` that leaves them out, or an Option/Result return type that reports them.",
            tally.failed, project.manifest.level
        );
    }
    Ok(Report {
        ok: tally.ok > 0,
        json: json!({"cases": recs.len(), "tally": tally.json(), "path": project.cases_path(), "not_reached": missed}),
        text,
    })
}

/// The answer that nearly every case has, and how many: generated inputs that all miss what the
/// original looks for, as text that isn't in the format it parses. A `bool` may well lean one way,
/// so it counts only if it's always the same.
fn one_answer(recs: &[CaseRec], sig: &Signature) -> Option<(usize, String)> {
    let mut counts: std::collections::HashMap<String, usize> = Default::default();
    for r in recs {
        if let Outcome::Ok(_) = r.expect {
            *counts.entry(r.expect.describe(sig)).or_default() += 1;
        }
    }
    let total: usize = counts.values().sum();
    let (answer, n) = counts.into_iter().max_by_key(|(_, n)| *n)?;
    let most = if sig.out_ty() == crate::sig::Ty::Bool {
        total
    } else {
        total * 95 / 100
    };
    (total >= 20 && n >= most && sig.out_ty() != crate::sig::Ty::Unit && !sig.params.is_empty())
        .then_some((n, answer))
}

pub fn save_cases(path: &Path, recs: &[CaseRec]) -> Result<()> {
    let mut s = String::new();
    for r in recs {
        s.push_str(&serde_json::to_string(r)?);
        s.push('\n');
    }
    std::fs::write(path, s)?;
    Ok(())
}

pub fn load_cases(project: &Project) -> Result<Vec<CaseRec>> {
    let path = project.cases_path();
    let text = std::fs::read_to_string(&path).with_context(|| {
        format!(
            "no recording at {}: run `rattle-anything record` first",
            path.display()
        )
    })?;
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).context("a corrupt line in cases.jsonl"))
        .collect()
}

#[derive(Default)]
pub struct Tally {
    pub ok: usize,
    pub failed: usize,
    pub range: usize,
    pub timeout: usize,
}

impl Tally {
    fn line(&self) -> String {
        format!(
            "{} returned a value, {} failed (error or abort), {} returned a value outside the type, {} timed out",
            self.ok, self.failed, self.range, self.timeout
        )
    }

    fn json(&self) -> Value {
        json!({"ok": self.ok, "failed": self.failed, "range": self.range, "timeout": self.timeout})
    }
}

pub fn tally(recs: &[CaseRec]) -> Tally {
    let mut t = Tally::default();
    for r in recs {
        match r.expect {
            Outcome::Ok(_) => t.ok += 1,
            Outcome::Err(_) | Outcome::Abort(_) => t.failed += 1,
            Outcome::Range(_) => t.range += 1,
            Outcome::Timeout(_) => t.timeout += 1,
        }
    }
    t
}

#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    Match,
    Mismatch,
    /// The original fails or overflows here, so a port that can't panic leaves the input out of
    /// its domain. The user accepts these, by count, in the contract lock.
    Excluded,
    /// The original timed out, so there's nothing to compare. The user accepts these with the
    /// excluded ones, since nothing says what the port does there.
    Skipped,
}

pub fn compare(sig: &Signature, level: Level, expected: &Outcome, got: &Outcome) -> Verdict {
    match (expected, got) {
        (Outcome::Timeout(_), _) => Verdict::Skipped,
        (Outcome::Ok(a), Outcome::Ok(b)) => {
            if wire::same(&sig.out_ty(), a, b) {
                Verdict::Match
            } else {
                Verdict::Mismatch
            }
        }
        (Outcome::Ok(_), _) => Verdict::Mismatch,
        // A panic-free port that panics can't prove, wherever the original stood.
        (_, Outcome::Abort(_)) if level >= Level::PanicFree => Verdict::Mismatch,
        (Outcome::Err(_) | Outcome::Abort(_), _) if level >= Level::PanicFree => Verdict::Excluded,
        (Outcome::Err(_) | Outcome::Abort(_), g) if g.is_failure() => Verdict::Match,
        (Outcome::Err(_) | Outcome::Abort(_), _) => Verdict::Mismatch,
        (Outcome::Range(_), _) => Verdict::Excluded,
    }
}

#[derive(Serialize, Deserialize)]
pub struct Comparison {
    pub matched: usize,
    pub mismatched: usize,
    pub excluded: usize,
    pub skipped: usize,
    #[serde(skip)]
    pub details: Vec<String>,
}

impl Comparison {
    pub fn passed(&self) -> bool {
        self.mismatched == 0 && self.matched > 0
    }

    /// "3/4 match", and how many cases had nothing to compare with.
    pub fn line(&self, what: &str) -> String {
        let mut s = format!("{}/{} {what}match", self.matched, self.compared());
        if self.excluded > 0 {
            let _ = write!(
                s,
                ", {} left out of the port's domain (the original fails there)",
                self.excluded
            );
        }
        if self.skipped > 0 {
            let _ = write!(
                s,
                ", {} NOT COMPARED (the original timed out)",
                self.skipped
            );
        }
        s
    }

    /// Whether held-out inputs passed. Ones where the original timed out are no evidence, so
    /// they can't be most of what was tried.
    pub fn enough(&self) -> bool {
        self.passed() && self.skipped <= self.compared()
    }

    pub fn compared(&self) -> usize {
        self.matched + self.mismatched
    }
}

pub fn compare_all(
    sig: &Signature,
    level: Level,
    recs: &[CaseRec],
    got: &HashMap<u64, Outcome>,
    label: &str,
) -> Comparison {
    let mut c = Comparison {
        matched: 0,
        mismatched: 0,
        excluded: 0,
        skipped: 0,
        details: vec![],
    };
    for r in recs {
        let g = got
            .get(&r.id)
            .cloned()
            .unwrap_or(Outcome::Timeout("no answer".into()));
        match compare(sig, level, &r.expect, &g) {
            Verdict::Match => c.matched += 1,
            Verdict::Excluded => c.excluded += 1,
            Verdict::Skipped => c.skipped += 1,
            Verdict::Mismatch => {
                c.mismatched += 1;
                if c.details.len() < 10 {
                    c.details.push(format!(
                        "- {}({}): expected {}, got {}\n  from {label} case {} ({})",
                        sig.name,
                        render_args(sig, &r.args),
                        r.expect.describe(sig),
                        g.describe(sig),
                        r.id,
                        r.source
                    ));
                }
            }
        }
    }
    c
}

pub fn render_args(sig: &Signature, args: &[Value]) -> String {
    sig.params
        .iter()
        .zip(args)
        .map(|(p, a)| wire::render(&p.ty, a))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(crate) fn as_cases(recs: &[CaseRec]) -> Vec<Case<'_>> {
    recs.iter()
        .map(|r| Case {
            id: r.id,
            args: &r.args,
        })
        .collect()
}

/// How long a port may take where the original gave no answer.
const NOTHING_TO_COMPARE: Duration = Duration::from_secs(1);

/// Runs the port on `recs`. When its function has a `requires`, inputs where the original gives
/// no answer aren't sent: they are what the `requires` is for, and a proved port has no check
/// left there, so a call could do anything, even to the cases after it. They count as left out.
pub fn run_port(
    project: &Project,
    port: &Harness,
    sig: &Signature,
    recs: &[CaseRec],
) -> Result<HashMap<u64, Outcome>> {
    let narrowed = crate::domain::narrowed_units(project)
        .unwrap_or_default()
        .contains(&project.sel);
    let (answered, rest): (Vec<&CaseRec>, Vec<&CaseRec>) = recs
        .iter()
        .partition(|r| matches!(r.expect, Outcome::Ok(_)));
    let ask = |port: &Harness, recs: &[&CaseRec]| {
        let cases: Vec<Case> = recs
            .iter()
            .map(|r| Case {
                id: r.id,
                args: &r.args,
            })
            .collect();
        runner::run(port, sig, &cases)
    };
    let mut got = ask(port, &answered)?;
    // Fewer answers: a mutant was given up on.
    if narrowed || rest.is_empty() || got.len() < answered.len() {
        return Ok(got);
    }
    // There is no answer to compare the port's with, only a panic to look out for. A slow port would take
    // as long as it may on each, and that would show nothing.
    let mut hasty = port.clone();
    if project.manifest.level > Level::Safe {
        hasty.case_timeout = hasty.case_timeout.min(NOTHING_TO_COMPARE);
    }
    got.extend(ask(&hasty, &rest)?);
    Ok(got)
}

/// Recorded answers that the original doesn't give when it's asked again, so the recording was
/// edited or is out of date. Held-out inputs can't show this, since they leave out what was
/// recorded. Inputs with no recorded answer aren't asked: the user accepts those by count.
pub fn stale_answers(project: &Project, recs: &[CaseRec]) -> Result<Vec<String>> {
    let sig = project.sig()?;
    let answered: Vec<CaseRec> = recs
        .iter()
        .filter(|r| matches!(r.expect, Outcome::Ok(_)))
        .cloned()
        .collect();
    let now = runner::run(&runners::original(project)?, &sig, &as_cases(&answered))?;
    Ok(answered
        .iter()
        .filter_map(|r| {
            let g = now
                .get(&r.id)
                .cloned()
                .unwrap_or(Outcome::Timeout("no answer".into()));
            (compare(&sig, Level::Safe, &r.expect, &g) != Verdict::Match).then(|| {
                format!(
                    "- {}({}): recorded {}, but the original now gives {}",
                    sig.name,
                    render_args(&sig, &r.args),
                    r.expect.describe(&sig),
                    g.describe(&sig)
                )
            })
        })
        .collect())
}

/// For a program unit, the recorded cases replayed through its built shell, end to end: stdin
/// and arguments in, stdout and status out. None for a function, or a `cmd:` runner.
pub fn shell_check(project: &Project, runner: &PortRunner) -> Result<Option<Comparison>> {
    if !project.is_program() {
        return Ok(None);
    }
    let Some(bin) = runners::shell_binary(project, runner)? else {
        return Ok(None);
    };
    let sig = project.sig()?;
    let recs = load_cases(project)?;
    let h = runners::program_harness(&[bin.display().to_string()], Shape::of(&sig))?;
    let got = runner::run(&h, &sig, &as_cases(&recs))?;
    Ok(Some(compare_all(
        &sig,
        project.manifest.level,
        &recs,
        &got,
        "recorded",
    )))
}

pub fn diff(project: &Project, runner: &PortRunner) -> Result<Report> {
    let fingerprint = crate::evidence::fingerprint(project)?;
    let sig = project.sig()?;
    let recs = load_cases(project)?;
    let harness = runners::port(project, runner)?;
    let got = run_port(project, &harness, &sig, &recs)?;
    let c = compare_all(&sig, project.manifest.level, &recs, &got, "recorded");
    let mut text = String::new();
    let _ = writeln!(text, "runner: {}", runner.label());
    let _ = writeln!(text, "{}", c.line("recorded cases "));
    for d in &c.details {
        let _ = writeln!(text, "{d}");
    }
    if c.mismatched > 10 {
        let _ = writeln!(text, "... and {} more", c.mismatched - 10);
    }
    let mut ok = c.passed();
    if c.passed()
        && let Some(s) = shell_check(project, runner)?
    {
        let _ = writeln!(
            text,
            "through the built program (shell/{}): {}/{} match",
            project.manifest.unit,
            s.matched,
            s.compared()
        );
        for d in &s.details {
            let _ = writeln!(text, "{d}");
        }
        ok &= s.passed();
    }
    if *runner == PortRunner::Preview {
        let _ = writeln!(
            text,
            "\nThis is a preview: rustc ran the port with its contracts stripped, so it says nothing about proofs."
        );
    } else if *runner == PortRunner::Unproved {
        let _ = writeln!(
            text,
            "\nRattle's compiler built the port without proofs (`link --unproved`), so it says nothing about proofs."
        );
    }
    let json = json!({
        "fingerprint": fingerprint, "passed": ok, "runner": runner.label(),
        "matched": c.matched, "mismatched": c.mismatched, "excluded": c.excluded,
        "skipped": c.skipped, "details": c.details,
    });
    std::fs::write(
        project
            .state()
            .join(format!("last-diff-{}.json", project.manifest.unit)),
        serde_json::to_string_pretty(&json)?,
    )?;
    Ok(Report { json, ok, text })
}

/// Select distinct inputs by their wire representation, across both generators.
fn held_inputs(
    sig: &Signature,
    base: &[Vec<Value>],
    program_args: Option<&[Vec<String>]>,
    count: usize,
    seed: u64,
    opts: &Options,
) -> Vec<(Vec<Value>, &'static str)> {
    let mut seen: HashSet<_> = base.iter().map(|a| inputs::key(sig, a)).collect();
    let fresh = if let Some(args) = program_args {
        inputs::program_inputs(Shape::of(sig), args, count * 2, seed)
    } else {
        // The random draws come last, and the recording has the edges already.
        let mut fresh = inputs::generate(sig, count * 2, seed, opts);
        fresh.reverse();
        fresh
    };
    let mut fresh = fresh.into_iter();
    let mut selected: Vec<_> = fresh
        .by_ref()
        .filter(|a| seen.insert(inputs::key(sig, a)))
        .take(count / 2)
        .map(|a| (a, "fresh"))
        .collect();
    let remaining = count - selected.len();
    let perturbed = if program_args.is_some() {
        inputs::program_perturb(Shape::of(sig), base, remaining, seed)
    } else {
        inputs::perturb(sig, base, remaining, seed, opts)
    };
    // Backfill collisions with unused draws, then walk small domains only
    // if there is still room. Stop as soon as the requested budget is met.
    let finite = inputs::exhaustive(sig).into_iter().flatten();
    selected.extend(
        perturbed
            .into_iter()
            .map(|a| (a, "perturbed"))
            .chain(fresh.map(|a| (a, "fresh")))
            .chain(finite.map(|a| (a, "exhaustive")))
            .filter(|(a, _)| seen.insert(inputs::key(sig, a)))
            .take(remaining),
    );
    selected
}

/// Fresh inputs from another seed, and nudges of recorded ones, run through both sides.
pub fn held_out(project: &Project, port: &Harness, count: usize) -> Result<(Comparison, usize)> {
    let sig = project.sig()?;
    let base: Vec<_> = load_cases(project)?.into_iter().map(|r| r.args).collect();
    let args = project
        .is_program()
        .then_some(project.manifest.original.args.as_slice());
    let seed = project.manifest.seed.wrapping_add(0x5eed_0000_0000);
    let inputs = held_inputs(&sig, &base, args, count, seed, &gen_options(project));
    let cases: Vec<Case> = inputs
        .iter()
        .enumerate()
        .map(|(i, (a, _))| Case {
            id: i as u64 + 1,
            args: a,
        })
        .collect();
    let original = runners::original(project)?;
    let expected = runner::run(&original, &sig, &cases)?;
    let held: Vec<CaseRec> = inputs
        .iter()
        .enumerate()
        .map(|(i, (a, src))| CaseRec {
            id: i as u64 + 1,
            args: a.clone(),
            expect: expected
                .get(&(i as u64 + 1))
                .cloned()
                .unwrap_or(Outcome::Timeout("no answer".into())),
            source: src.to_string(),
        })
        .collect();
    let got = run_port(project, port, &sig, &held)?;
    let n = held.len();
    Ok((
        compare_all(&sig, project.manifest.level, &held, &got, "held-out"),
        n,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sig::Signature;

    #[test]
    fn held_out_covers_remaining_bytes_once_and_respects_the_budget() {
        let sig = Signature::parse("fn identity(x: u8) -> u8").unwrap();
        let opts = Options::default();
        let base = inputs::generate(&sig, 200, 1, &opts);
        let seed = 1 + 0x5eed_0000_0000;
        for count in [0, 20, 56, 100] {
            let cases = held_inputs(&sig, &base, None, count, seed, &opts);
            let mut seen: HashSet<_> = base.iter().map(|a| inputs::key(&sig, a)).collect();
            assert_eq!(cases.len(), count.min(56));
            for (args, _) in cases {
                assert!(seen.insert(inputs::key(&sig, &args)), "duplicate {args:?}");
            }
            assert_eq!(seen.len(), (200 + count).min(256));
        }
    }

    #[test]
    fn finite_products_and_sums_are_enumerated_once() {
        let env = crate::sig::parse_structs("enum D { A, B(bool) }");
        let sig = Signature::parse_with(
            "fn f(x: Option<D>, y: Result<[bool; 2], bool>) -> bool",
            &env,
        )
        .unwrap();
        let all = inputs::exhaustive(&sig).unwrap();
        let keys: HashSet<_> = all.map(|a| inputs::key(&sig, &a)).collect();
        assert_eq!(keys.len(), 24);
        let large = Signature::parse("fn large(a: u16, b: bool) -> bool").unwrap();
        assert!(inputs::exhaustive(&large).is_none());
    }

    #[test]
    fn timeouts_are_no_evidence() {
        let sig = Signature::parse("fn f(a: u8) -> u8").unwrap();
        let recs: Vec<CaseRec> = (1..=5)
            .map(|id| CaseRec {
                id,
                args: vec![json!(id)],
                expect: if id == 1 {
                    Outcome::Ok(json!(0))
                } else {
                    Outcome::Timeout("slow".into())
                },
                source: "given".into(),
            })
            .collect();
        let got = (1..=5).map(|id| (id, Outcome::Ok(json!(0)))).collect();
        let c = compare_all(&sig, Level::Correct, &recs, &got, "held-out");
        assert_eq!((c.matched, c.skipped), (1, 4));
        assert!(!c.enough(), "one answer in five");
        assert!(c.line("").contains("4 NOT COMPARED"));
        let c = compare_all(&sig, Level::Correct, &recs[1..], &got, "held-out");
        assert!(!c.enough() && !c.passed(), "nothing compared");
        let c = compare_all(&sig, Level::Correct, &recs[..2], &got, "held-out");
        assert!(c.enough());
    }

    #[test]
    fn verdicts_by_level() {
        let sig = Signature::parse("fn f(a: u8) -> u8").unwrap();
        let ok = |n: u64| Outcome::Ok(json!(n));
        let err = Outcome::Err("ValueError".into());
        let abort = Outcome::Abort("SIGILL".into());
        assert_eq!(compare(&sig, Level::Safe, &ok(1), &ok(1)), Verdict::Match);
        assert_eq!(
            compare(&sig, Level::Safe, &ok(1), &ok(2)),
            Verdict::Mismatch
        );
        assert_eq!(compare(&sig, Level::Safe, &err, &abort), Verdict::Match);
        assert_eq!(compare(&sig, Level::Safe, &err, &ok(0)), Verdict::Mismatch);
        assert_eq!(compare(&sig, Level::Total, &err, &ok(0)), Verdict::Excluded);
        assert_eq!(compare(&sig, Level::Total, &err, &abort), Verdict::Mismatch);
        assert_eq!(
            compare(&sig, Level::Correct, &ok(3), &abort),
            Verdict::Mismatch
        );
        assert_eq!(
            compare(&sig, Level::Correct, &Outcome::Range("big".into()), &ok(0)),
            Verdict::Excluded
        );
    }
}
