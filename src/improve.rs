//! `improve`: a port that is rewritten to be faster, again and again, and can't get wrong.
//!
//! Someone, most likely an AI, rewrites the port in place. `improve` runs the gate with Rattle on it and
//! times it. It keeps the new version only if everything is proved against the same locked contract, and it
//! is faster. If not, the last proved version goes back in its place. So nobody has to read the new code:
//! whatever it does, the folder holds a version that is proved.
//!
//! `versions/N` has each version that was kept, `versions/refused/N` those that weren't, and
//! `versions/log.jsonl` what became of every try.

use crate::check::{self, Report};
use crate::gate::{self, GateArgs, LockState};
use crate::lint::files_under;
use crate::project::{Level, MANIFEST, Project};
use crate::runner::Harness;
use crate::runners::{self, PortRunner};
use crate::sig::Signature;
use crate::wire;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::fs::File;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// What a rewrite may change. The gate checks what these say.
const REWRITTEN: [&str; 3] = ["src", "proofs", "BUILD.bazel"];
/// What a writer has to leave as it was, besides the rest of the gate's checks.
const AGREED: [&str; 4] = [MANIFEST, "specs", "lemmas", "versions"];

/// How long one call may take before it counts as too slow to time.
const PATIENCE: Duration = Duration::from_secs(120);
/// Timer noise isn't a gain.
const GAIN: f64 = 0.97;
/// A quick function is called so often that a run takes about this long.
const RUN: f64 = 0.1;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Try {
    /// Its number among the kept ones, or among the refused.
    pub number: usize,
    pub kept: bool,
    pub note: String,
    /// The gate's step that failed first, or `slower`. Empty for a kept one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// What the gate said there.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// Whether it matched the original on every recorded and fresh input.
    pub cases: bool,
    /// The input that it was timed on.
    pub at: Vec<Value>,
    /// Seconds for one call. None: longer than `improve` waits, or it gave no answer.
    pub seconds: Option<f64>,
    /// The same for the version before, timed in turns with this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<Value>,
    /// The hash of the locked contract, which is the same for all versions.
    pub contract: String,
}

pub struct Args {
    pub unit: Option<String>,
    /// The arguments to time it on, as a JSON array.
    pub at: Option<String>,
    pub note: Option<String>,
    /// A command that rewrites the port, run in its folder with what it needs to know on stdin.
    pub with: Option<String>,
    pub rounds: usize,
    pub runner: PortRunner,
}

fn versions(project: &Project) -> PathBuf {
    project.dir.join("versions")
}

pub fn log(project: &Project) -> Result<Vec<Try>> {
    let path = versions(project).join("log.jsonl");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Ok(vec![]);
    };
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).with_context(|| format!("reading {}", path.display())))
        .collect()
}

fn last_kept(log: &[Try]) -> Option<&Try> {
    log.iter().rev().find(|t| t.kept)
}

/// `improve DIR` alone: every try so far.
pub fn show(project: &Project) -> Result<Report> {
    let log = log(project)?;
    let mut text = String::new();
    if log.is_empty() {
        let _ = writeln!(
            text,
            "No versions yet. `rattle-anything improve {} --at '[ARGUMENTS]'` takes the port as it is for version 1, once the gate passes.",
            project.dir.display()
        );
    } else {
        text.push_str(&table(project, &log)?);
        text.push_str(
            "To judge a rewrite of it, run `improve` with --note and a few words on what is new.\n",
        );
    }
    Ok(Report {
        text,
        ok: true,
        json: json!({"tries": log}),
    })
}

fn table(project: &Project, log: &[Try]) -> Result<String> {
    let mut s = String::new();
    let first = log.iter().find(|t| t.kept).and_then(|t| t.seconds);
    for t in log {
        let name = if t.kept {
            format!("version {}", t.number)
        } else {
            format!("refused {}", t.number)
        };
        let speed = match (t.seconds, first) {
            // Wrong answers have no speed to be proud of.
            (Some(s), Some(f)) if t.kept && f / s >= 1.05 => {
                format!("{}, {} times as fast as version 1", human(s), times(f / s))
            }
            (Some(s), _) => human(s),
            (None, _) if t.kept => format!("more than {} s", PATIENCE.as_secs()),
            (None, _) => "not timed".into(),
        };
        let _ = writeln!(s, "{name:<11} {}: {speed}", t.note);
        if !t.kept {
            let _ = writeln!(s, "{:11} {}", "", refusal(t));
        }
    }
    if let Some(t) = last_kept(log) {
        let sig = project.sig()?;
        let _ = writeln!(
            s,
            "\nTimed on {}({}). The port is version {}, and Rattle checked it against the locked contract.",
            sig.name,
            check::render_args(&sig, &t.at),
            t.number
        );
    }
    Ok(s)
}

fn refusal(t: &Try) -> String {
    match t.why.as_str() {
        "slower" => "proved, but not faster".into(),
        "proofs" if t.cases => "every test passes, but Rattle doesn't accept the proof".into(),
        "proofs" => "Rattle doesn't accept the proof".into(),
        "recorded" | "held-out" if t.detail.contains("got abort") => "crashes".into(),
        "recorded" | "held-out" => "gives other answers than the original".into(),
        "contract" => "changes what was agreed".into(),
        "build" => "doesn't build".into(),
        other => format!("the gate's `{other}` step fails"),
    }
}

pub fn improve(project: &Project, args: &Args) -> Result<Report> {
    if project.manifest.level != Level::Correct {
        bail!(
            "`improve` needs L3 correct, and this port is at {}. Below that Rattle doesn't prove that the answers are right, so a faster version could give wrong ones",
            project.manifest.level
        );
    }
    let contract = match gate::lock_state(project)? {
        LockState::Matches => contract_hash(project),
        // A rewrite may have touched it, which the gate says below. Without a lock there is nothing to keep to.
        LockState::Changed { .. } | LockState::Broken(_) if last_kept(&log(project)?).is_some() => {
            contract_hash(project)
        }
        _ => bail!(
            "every version is held to the same contract, so the user has to lock it first: `rattle-anything contract review`, then `contract lock`"
        ),
    };
    let view = match &args.unit {
        Some(_) => project.views(args.unit.as_deref())?.remove(0),
        None => project.view(0),
    };
    let sig = view.sig()?;
    let so_far = log(project)?;
    let at = match (&args.at, so_far.last()) {
        (Some(text), _) => input(&sig, text)?,
        (None, Some(t)) => t.at.clone(),
        (None, None) => bail!(
            "say which input to time it on, as a JSON array of the arguments: --at '[1000000]'. Pick one that is slow, since that is what gets faster"
        ),
    };
    let mut text = String::new();
    if last_kept(&so_far).is_none() {
        let t = first(project, &view, &sig, args, &at, &contract)?;
        text.push_str(&t.0);
        if !t.1 || args.with.is_none() {
            return finish(project, text, t.1);
        }
    }
    let Some(command) = &args.with else {
        let note = args.note.clone().unwrap_or_default();
        let (said, kept) = attempt(project, &view, &sig, args, &at, &contract, &note)?;
        text.push_str(&said);
        return finish(project, text, kept);
    };
    let mut any = false;
    for round in 0..args.rounds.max(1) {
        eprintln!("round {} of {}: `{command}`", round + 1, args.rounds.max(1));
        let before = Agreed::read(project)?;
        let said = write(project, &sig, command, &at);
        // The contract is the user's. A writer that changes it, or locks another one, gets no further.
        let touched = before.changed(project)?;
        if touched {
            before.put_back(project)?;
        }
        let note = args.note.clone().unwrap_or(said?);
        if touched {
            let t = refuse(
                project,
                &note,
                "contract",
                "It changed the contract, the specs, the lemmas or the lock, which are the user's.",
                false,
                None,
                None,
                &at,
                &contract,
            )?;
            let _ = writeln!(text, "{}", told(&t, &sig));
            continue;
        }
        let (said, kept) = attempt(project, &view, &sig, args, &at, &contract, &note)?;
        text.push_str(&said);
        any |= kept;
    }
    finish(project, text, any)
}

fn finish(project: &Project, mut text: String, ok: bool) -> Result<Report> {
    let log = log(project)?;
    if log.len() > 1 {
        let _ = write!(text, "\n{}", table(project, &log)?);
    }
    Ok(Report {
        text,
        ok,
        json: json!({"kept": ok, "tries": log}),
    })
}

fn contract_hash(project: &Project) -> String {
    project
        .manifest
        .lock
        .as_ref()
        .map(|l| l.hash.clone())
        .unwrap_or_default()
}

fn input(sig: &Signature, text: &str) -> Result<Vec<Value>> {
    let v: Vec<Value> = serde_json::from_str(text)
        .context("--at takes a JSON array with one value for each parameter")?;
    if v.len() != sig.params.len() {
        bail!(
            "--at has {} values, and `{}` takes {}",
            v.len(),
            sig.name,
            sig.params.len()
        );
    }
    line(sig, &v)?;
    Ok(v)
}

fn line(sig: &Signature, args: &[Value]) -> Result<String> {
    let mut s = String::from("1");
    for (p, a) in sig.params.iter().zip(args) {
        s.push('\t');
        s.push_str(&wire::encode(&p.ty, a)?);
    }
    s.push('\n');
    Ok(s)
}

/// The port as it is, for version 1: `improve` starts from something proved.
fn first(
    project: &Project,
    view: &Project,
    sig: &Signature,
    args: &Args,
    at: &[Value],
    contract: &str,
) -> Result<(String, bool)> {
    let judged = judge(project, args)?;
    if !judged.passed {
        return Ok((
            format!(
                "The port doesn't pass the gate yet, so there is nothing to start from.\n\n{}",
                judged.text
            ),
            false,
        ));
    }
    let h = runners::port(view, &args.runner)?;
    let one = time(&workshop(project)?, &h, &line(sig, at)?, PATIENCE)?;
    let t = Try {
        number: 1,
        kept: true,
        note: args.note.clone().unwrap_or("the first".into()),
        why: String::new(),
        detail: String::new(),
        cases: true,
        at: at.to_vec(),
        seconds: one.as_ref().map(|t| t.seconds),
        before: None,
        answer: one.and_then(|t| answer(sig, &t.said)),
        contract: contract.to_string(),
    };
    keep(project, &h, &t)?;
    Ok((format!("{}\n", told(&t, sig)), true))
}

struct Judged {
    passed: bool,
    why: String,
    detail: String,
    cases: bool,
    text: String,
}

/// The gate, whole: every check that a port has to pass, and Rattle's proofs.
fn judge(project: &Project, args: &Args) -> Result<Judged> {
    let r = match gate::gate(
        project,
        &GateArgs {
            runner: args.runner.clone(),
            held_out: 100,
            accept_excluded: None,
            signers: crate::sign::signers(None),
        },
    ) {
        Ok(r) => r,
        // It doesn't compile, so the gate had nothing to run.
        Err(e) => {
            let log = format!("{e:#}");
            if !runners::blames_the_source(&log) {
                return Err(e);
            }
            return Ok(Judged {
                passed: false,
                why: "build".into(),
                detail: errors(&log),
                cases: false,
                text: log,
            });
        }
    };
    let steps = r.json["steps"].as_array().cloned().unwrap_or_default();
    let failed = |name: &str| {
        steps
            .iter()
            .any(|s| s["name"] == name && s["status"] == "fail")
    };
    let first = steps.iter().find(|s| s["status"] == "fail");
    let word = |s: Option<&Value>, key: &str| {
        s.and_then(|s| s[key].as_str())
            .unwrap_or_default()
            .to_string()
    };
    Ok(Judged {
        passed: r.ok,
        why: word(first, "name"),
        detail: crate::runner::tail(&word(first, "detail"), 30),
        cases: !failed("recorded") && !failed("held-out"),
        text: r.text,
    })
}

fn errors(log: &str) -> String {
    let lines: Vec<&str> = log
        .lines()
        .filter(|l| l.starts_with("error") || l.trim_start().starts_with("--> "))
        .take(10)
        .collect();
    lines.join("\n")
}

/// Judges what is in the folder now against the last version that was kept.
fn attempt(
    project: &Project,
    view: &Project,
    sig: &Signature,
    args: &Args,
    at: &[Value],
    contract: &str,
    note: &str,
) -> Result<(String, bool)> {
    let so_far = log(project)?;
    let last = last_kept(&so_far).context("no version to compare with")?;
    if last.contract != contract {
        bail!(
            "the contract was locked again after version {}, so `improve` can't compare what the two promise. To start over from the port as it is, move {} away",
            last.number,
            versions(project).display()
        );
    }
    let home = versions(project).join(last.number.to_string());
    if same_files(project, &home)? {
        return Ok((
            format!(
                "The port is still version {}. Rewrite it in {}, then run this again.\n",
                last.number,
                project.port_root()?.display()
            ),
            false,
        ));
    }
    let note = if note.is_empty() { "no note" } else { note };
    let judged = judge(project, args)?;
    let new = runners::port(view, &args.runner);
    let mut timed = None;
    if let Ok(new) = &new {
        let old = best(project, view, args, last)?;
        timed = Some(race(&workshop(project)?, &old, new, &line(sig, at)?)?);
    }
    let (before, after) = timed.unwrap_or((None, None));
    let seconds = after.as_ref().map(|t| t.seconds);
    let said = after.as_ref().and_then(|t| answer(sig, &t.said));
    let old_seconds = before.as_ref().map(|t| t.seconds);
    if !judged.passed {
        let said_after = |mut said: String| -> Result<String> {
            if !matches!(gate::lock_state(project)?, LockState::Matches) {
                said.push_str(
                    "  The contract still isn't the locked one, since specs/, lemmas/ or rattle-anything.json changed too. `improve` leaves those to you.\n\n",
                );
            }
            Ok(said)
        };
        let t = refuse(
            project,
            note,
            &judged.why,
            &judged.detail,
            judged.cases,
            seconds,
            old_seconds,
            at,
            contract,
        )?;
        return Ok((said_after(format!("{}\n", told(&t, sig)))?, false));
    }
    let faster = match (old_seconds, seconds) {
        (Some(old), Some(new)) => new <= old * GAIN,
        (None, new) => new.is_some(),
        (Some(_), None) => false,
    };
    if !faster {
        let t = refuse(
            project,
            note,
            "slower",
            "",
            true,
            seconds,
            old_seconds,
            at,
            contract,
        )?;
        return Ok((format!("{}\n", told(&t, sig)), false));
    }
    let t = Try {
        number: last.number + 1,
        kept: true,
        note: note.to_string(),
        why: String::new(),
        detail: String::new(),
        cases: true,
        at: at.to_vec(),
        seconds,
        before: old_seconds,
        answer: said,
        contract: contract.to_string(),
    };
    keep(project, &new?, &t)?;
    Ok((format!("{}\n", told(&t, sig)), true))
}

/// One try in words.
fn told(t: &Try, sig: &Signature) -> String {
    let mut s = String::new();
    let call = format!("{}({})", sig.name, check::render_args(sig, &t.at));
    let mut speed = match t.seconds {
        Some(s) => format!("{call} takes {}", human(s)),
        None if t.kept => format!("{call} takes more than {} s", PATIENCE.as_secs()),
        None => format!("{call} wasn't timed to the end"),
    };
    if let (Some(new), Some(old)) = (t.seconds, t.before) {
        let _ = write!(speed, ", where the version before takes {}", human(old));
        if t.kept && old / new >= 1.05 {
            let _ = write!(speed, ": {} times as fast", times(old / new));
        }
    }
    if t.kept {
        let _ = writeln!(s, "Kept, as version {}: {}", t.number, t.note);
        let _ = writeln!(s, "  proved against the locked contract, for every input");
        let _ = writeln!(s, "  {speed}");
        if let Some(a) = &t.answer {
            let _ = writeln!(s, "  the answer there is {a}");
        }
        return s;
    }
    let _ = writeln!(s, "Refused: {}", t.note);
    let _ = writeln!(s, "  {}", refusal(t));
    for l in t.detail.lines().take(12) {
        let _ = writeln!(s, "    {l}");
    }
    let _ = writeln!(s, "  {speed}");
    let _ = writeln!(
        s,
        "  The last proved version is back in its place, and this one is in versions/refused/{}.",
        t.number
    );
    s
}

fn append(project: &Project, t: &Try) -> Result<()> {
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(versions(project).join("log.jsonl"))?;
    writeln!(f, "{}", serde_json::to_string(t)?)?;
    Ok(())
}

/// Copies what a rewrite may change from `from` to `to`, in place of what `to` has.
fn copy_version(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for name in REWRITTEN {
        let (from, to) = (from.join(name), to.join(name));
        if to.is_dir() {
            std::fs::remove_dir_all(&to).with_context(|| format!("clearing {}", to.display()))?;
        } else if to.exists() {
            std::fs::remove_file(&to)?;
        }
        for file in files_at(&from) {
            let to = match file.strip_prefix(&from) {
                Ok(rest) if !rest.as_os_str().is_empty() => to.join(rest),
                _ => to.clone(),
            };
            std::fs::create_dir_all(to.parent().context("a file's folder")?)?;
            std::fs::copy(&file, &to).with_context(|| format!("copying {}", file.display()))?;
        }
    }
    Ok(())
}

fn files_at(path: &Path) -> Vec<PathBuf> {
    if path.is_file() {
        vec![path.to_path_buf()]
    } else {
        files_under(path)
    }
}

/// Every file under the names, with its text, by its path from `dir`.
fn read_files(dir: &Path, names: &[&str]) -> Result<Vec<(PathBuf, Vec<u8>)>> {
    let mut out = Vec::new();
    for name in names {
        for file in files_at(&dir.join(name)) {
            let text =
                std::fs::read(&file).with_context(|| format!("reading {}", file.display()))?;
            out.push((file.strip_prefix(dir)?.to_path_buf(), text));
        }
    }
    Ok(out)
}

fn same_files(project: &Project, version: &Path) -> Result<bool> {
    Ok(read_files(&project.dir, &REWRITTEN)? == read_files(version, &REWRITTEN)?)
}

/// What a writer must not touch, as it was before it ran.
struct Agreed(Vec<(PathBuf, Vec<u8>)>);

impl Agreed {
    fn read(project: &Project) -> Result<Agreed> {
        Ok(Agreed(read_files(&project.dir, &AGREED)?))
    }

    fn changed(&self, project: &Project) -> Result<bool> {
        Ok(self.0 != read_files(&project.dir, &AGREED)?)
    }

    fn put_back(&self, project: &Project) -> Result<()> {
        for (path, _) in read_files(&project.dir, &AGREED)? {
            if !self.0.iter().any(|(p, _)| *p == path) {
                std::fs::remove_file(project.dir.join(path))?;
            }
        }
        for (path, text) in &self.0 {
            let to = project.dir.join(path);
            std::fs::create_dir_all(to.parent().context("a file's folder")?)?;
            std::fs::write(to, text)?;
        }
        Ok(())
    }
}

fn binary(project: &Project) -> PathBuf {
    project.state().join("improve/best")
}

/// A folder for what the programs read and write while they are timed.
fn workshop(project: &Project) -> Result<PathBuf> {
    let dir = project.state().join("improve");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn keep(project: &Project, h: &Harness, t: &Try) -> Result<()> {
    copy_version(&project.dir, &versions(project).join(t.number.to_string()))?;
    save_binary(project, h)?;
    append(project, t)
}

/// The next build writes over the program, and the next version is timed against this one.
fn save_binary(project: &Project, h: &Harness) -> Result<()> {
    let to = binary(project);
    std::fs::create_dir_all(to.parent().context("a file's folder")?)?;
    let _ = std::fs::remove_file(&to);
    std::fs::copy(&h.program, &to).with_context(|| format!("copying {}", h.program))?;
    Ok(())
}

/// Sets the port aside as refused, and puts the last proved version back.
#[allow(clippy::too_many_arguments)]
fn refuse(
    project: &Project,
    note: &str,
    why: &str,
    detail: &str,
    cases: bool,
    seconds: Option<f64>,
    before: Option<f64>,
    at: &[Value],
    contract: &str,
) -> Result<Try> {
    let so_far = log(project)?;
    let last = last_kept(&so_far).context("no version to go back to")?;
    let t = Try {
        number: so_far.iter().filter(|t| !t.kept).count() + 1,
        kept: false,
        note: note.to_string(),
        why: why.to_string(),
        detail: detail.to_string(),
        cases,
        at: at.to_vec(),
        seconds,
        before,
        answer: None,
        contract: contract.to_string(),
    };
    let aside = versions(project).join("refused").join(t.number.to_string());
    copy_version(&project.dir, &aside)?;
    append(project, &t)?;
    copy_version(
        &versions(project).join(last.number.to_string()),
        &project.dir,
    )?;
    Ok(t)
}

/// The program of the last kept version. After a fresh clone it has to be built again, in the port's place.
fn best(project: &Project, view: &Project, args: &Args, last: &Try) -> Result<Harness> {
    let path = binary(project);
    if !path.exists() {
        let aside = project.state().join("improve/now");
        copy_version(&project.dir, &aside)?;
        copy_version(
            &versions(project).join(last.number.to_string()),
            &project.dir,
        )?;
        let built = runners::port(view, &args.runner).and_then(|h| save_binary(project, &h));
        copy_version(&aside, &project.dir)?;
        built.context("building the last version again, to time the new one against it")?;
        // The port's own program is the one that Bazel has to make last.
        runners::port(view, &args.runner)?;
    }
    let mut h = Harness::new(std::fs::canonicalize(&path)?.display().to_string(), vec![]);
    h.prelude = view.unit_line();
    Ok(h)
}

struct Timed {
    seconds: f64,
    /// The answer, as the harness wrote it.
    said: String,
}

/// Both versions on the same input, in turns, so that a busy machine slows both.
fn race(
    dir: &Path,
    old: &Harness,
    new: &Harness,
    line: &str,
) -> Result<(Option<Timed>, Option<Timed>)> {
    let before = time(dir, old, line, PATIENCE)?;
    let limit = before.as_ref().map_or(PATIENCE, |t| {
        Duration::from_secs_f64((t.seconds * 3.0).max(2.0)).min(PATIENCE)
    });
    let after = time(dir, new, line, limit)?;
    let (mut before, mut after) = match (before, after) {
        (Some(before), Some(after)) => (before, after),
        one => return Ok(one),
    };
    // Far apart, or slow: a second look tells nothing new.
    if after.seconds < before.seconds / 2.0 || before.seconds > 5.0 {
        return Ok((Some(before), Some(after)));
    }
    for _ in 0..2 {
        for (h, t) in [(old, &mut before), (new, &mut after)] {
            if let Some(again) = time(dir, h, line, PATIENCE)? {
                t.seconds = t.seconds.min(again.seconds);
            }
        }
    }
    Ok((Some(before), Some(after)))
}

/// Seconds for one call, without starting the program: the least of a few runs. None if a call takes longer
/// than `limit`, or gives no answer.
fn time(dir: &Path, h: &Harness, line: &str, limit: Duration) -> Result<Option<Timed>> {
    let mut idle = f64::MAX;
    for _ in 0..5 {
        if let Some((t, _)) = run(dir, h, line, 0, limit)? {
            idle = idle.min(t);
        }
    }
    let mut calls = 1usize;
    loop {
        let Some((took, said)) = run(dir, h, line, calls, limit)? else {
            return Ok(None);
        };
        if said.is_empty() {
            return Ok(None);
        }
        let each = (took - idle).max(1e-9) / calls as f64;
        // 64 MB of input is enough.
        let most = (1 << 26) / line.len();
        if took - idle < RUN && calls < most {
            let next = (1.2 * RUN / each).ceil() as usize;
            calls = next.clamp(calls * 2, calls * 1000).min(most);
            continue;
        }
        let mut least = took;
        for _ in 0..if took < 1.0 { 4 } else { 0 } {
            if let Some((t, _)) = run(dir, h, line, calls, limit)? {
                least = least.min(t);
            }
        }
        return Ok(Some(Timed {
            seconds: (least - idle).max(1e-9) / calls as f64,
            said,
        }));
    }
}

/// Runs the program on `calls` copies of the case. How long it took, and what it said to the first.
fn run(
    dir: &Path,
    h: &Harness,
    line: &str,
    calls: usize,
    limit: Duration,
) -> Result<Option<(f64, String)>> {
    let paths = [dir.join("in"), dir.join("out")];
    let text = h.prelude.clone().unwrap_or_default() + &line.repeat(calls);
    std::fs::write(&paths[0], text)?;
    let start = Instant::now();
    let mut child = Command::new(&h.program)
        .args(&h.args)
        .stdin(File::open(&paths[0])?)
        .stdout(File::create(&paths[1])?)
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("starting `{}`", h.display()))?;
    // Many calls may take as long as one that is allowed to be slow.
    let limit = limit.max(Duration::from_secs(1));
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        std::thread::sleep(Duration::from_micros(200));
    };
    let took = start.elapsed().as_secs_f64();
    if !status.success() {
        return Ok(None);
    }
    let said = std::io::BufRead::lines(std::io::BufReader::new(File::open(&paths[1])?))
        .map_while(|l| l.ok())
        .find_map(|l| l.strip_prefix("1\tok\t").map(String::from))
        .unwrap_or_default();
    Ok(Some((took, said)))
}

fn answer(sig: &Signature, said: &str) -> Option<Value> {
    wire::decode(&sig.out_ty(), said).ok()
}

/// Has `command` rewrite the port. Its last line of output is the note.
fn write(project: &Project, sig: &Signature, command: &str, at: &[Value]) -> Result<String> {
    let mut child = Command::new("sh")
        .args(["-c", command])
        .current_dir(&project.dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .with_context(|| format!("starting `{command}`"))?;
    let brief = brief(project, sig, at)?;
    let mut stdin = child.stdin.take().context("the writer's stdin")?;
    // A writer that doesn't read all of it is fine.
    let feeder = std::thread::spawn(move || {
        let _ = stdin.write_all(brief.as_bytes());
    });
    let out = child.wait_with_output()?;
    let _ = feeder.join();
    if !out.status.success() {
        bail!(
            "`{command}` failed: {}. The port may hold half of a rewrite; the last proved version is in versions/",
            out.status
        );
    }
    let said = String::from_utf8_lossy(&out.stdout);
    let last = said.lines().rev().find(|l| !l.trim().is_empty());
    Ok(last.unwrap_or("no note").trim().chars().take(120).collect())
}

/// What a writer has to know.
pub fn brief(project: &Project, sig: &Signature, at: &[Value]) -> Result<String> {
    let log = log(project)?;
    let mut s = format!(
        "Make `{}` faster. This folder holds its port to Rattle, a language like Rust whose compiler checks proofs. \
         The port is proved, and yours is kept only if Rattle proves it too and it is faster on {}({}).\n\n\
         - Change only src/ and proofs/. The contract, specs/, lemmas/ and rattle-anything.json are the user's: a version that changes them is refused.\n\
         - A better method gains more than a tweak. Tests can't save a wrong one: they are few, and the proof is about every input.\n\
         - `rattle-anything goals .` lists what isn't proved yet, `rattle-anything diff . --runner preview` compares the answers with the original's in seconds, and `rattle-anything explain proofs` says how to prove.\n\
         - Don't lock the contract, and don't run `improve`: it judges your version when you are done.\n\
         - Make the last line of your output a few words on what you changed.\n\n",
        sig.name,
        sig.name,
        check::render_args(sig, at)
    );
    let _ = writeln!(s, "What was tried so far:\n\n{}", table(project, &log)?);
    if let Some(t) = log.last().filter(|t| !t.kept && !t.detail.is_empty()) {
        let _ = writeln!(
            s,
            "The last try is in versions/refused/{}. What the gate said:\n\n{}\n",
            t.number, t.detail
        );
    }
    let _ = writeln!(s, "The contract:\n\n{}", gate::contract_snapshot(project)?);
    Ok(s)
}

/// 65.1 s, 137 ms, 71.3 µs.
pub fn human(seconds: f64) -> String {
    let (n, unit) = match seconds {
        s if s >= 1.0 => (s, "s"),
        s if s >= 1e-3 => (s * 1e3, "ms"),
        s if s >= 1e-6 => (s * 1e6, "µs"),
        s => (s * 1e9, "ns"),
    };
    let digits = if n >= 100.0 {
        0
    } else if n >= 10.0 {
        1
    } else {
        2
    };
    format!("{n:.digits$} {unit}")
}

/// 1.4, 12, 48,000: no more digits than a timer is good for.
pub fn times(ratio: f64) -> String {
    if ratio < 10.0 {
        return format!("{ratio:.1}");
    }
    let scale = 10f64.powi(ratio.log10().floor() as i32 - 1);
    let whole = ((ratio / scale).round() * scale) as u64;
    let digits = whole.to_string();
    let mut s = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            s.push(',');
        }
        s.push(c);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_for_people() {
        assert_eq!(human(65.1), "65.1 s");
        assert_eq!(human(0.1374), "137 ms");
        assert_eq!(human(0.0000713), "71.3 µs");
        assert_eq!(human(3e-9), "3.00 ns");
        assert_eq!(times(1.44), "1.4");
        assert_eq!(times(47_812.0), "48,000");
        assert_eq!(times(913_000.0), "910,000");
        assert_eq!(times(12.4), "12");
    }
}
