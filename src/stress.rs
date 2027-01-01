//! `stress`: what the proofs leave out, tried on many inputs.
//!
//! Rattle proves things about what its own compiler made of the source. Its threat model says that this step can
//! go wrong without a word, and that a program which runs out of stack meets any contract. So this runs the port
//! as two compilers build it, Rattle's and rustc, and compares their answers, and it measures how much stack
//! Rattle's build takes and how that grows with the input. It is no proof and has no part in the gate.

use crate::check::{self, Report};
use crate::inputs::{self, Rng};
use crate::project::Project;
use crate::reach::{Explorer, Map, News, Reach};
use crate::runner::{self, Case, Harness, Outcome};
use crate::runners::{self, PortRunner, Watched};
use crate::sig::{IntKind, Signature, Ty};
use crate::{source, wire};
use anyhow::{Context, Result, bail};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

/// New inputs in each round of the search, and how long it goes on, unless this many rounds find nothing new.
const HUNT: (usize, usize, Duration) = (400, 3, Duration::from_secs(6));
/// How long all inputs may take in one build. Slow functions get fewer.
const BUDGET: Duration = Duration::from_secs(6);
/// How long to look for a smaller input for each difference.
const SHRINK: Duration = Duration::from_secs(8);
/// The stack that Linux gives a program unless told otherwise, in KB.
const STACK: u64 = 8192;
/// How long one large input may take, and all of them.
const LARGE: (Duration, Duration) = (Duration::from_secs(2), Duration::from_secs(12));
/// The sizes that an argument is grown to.
const SIZES: [u64; 6] = [1_000, 4_000, 16_000, 64_000, 256_000, 1_000_000];
/// Growth of less than this, in KB, may be chance.
const NOISE: u64 = 16;
/// How many functions to try at once.
const UNITS: usize = 4;
/// So many inputs without an answer are enough.
const HOPELESS: usize = 5;

#[derive(Clone, Copy)]
pub struct Look<'a> {
    pub count: usize,
    pub seed: u64,
    pub given: Option<&'a Path>,
    pub runner: &'a PortRunner,
}

/// How the two builds can differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// Two answers.
    Answer,
    /// Rattle's build dies where rustc's answers.
    Dies,
    /// rustc's build panics where Rattle's shouldn't be able to, or doesn't.
    Panics,
    /// Rattle's build gives no answer where rustc's does.
    Silent,
}

impl Kind {
    fn title(self) -> &'static str {
        match self {
            Kind::Answer => "They answer something else",
            Kind::Dies => "Rattle's build dies and rustc's answers",
            Kind::Panics => "rustc's build panics and Rattle's has no reason to",
            Kind::Silent => "Rattle's build gives no answer in time and rustc's does",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Difference {
    pub kind: Kind,
    /// How many of the inputs differ like that.
    pub inputs: usize,
    pub args: Vec<Value>,
    pub call: String,
    pub rattle: String,
    pub rustc: String,
}

/// What came of one input.
enum Pair {
    Same,
    /// The contract leaves it out, or there is nothing to compare with.
    LeftOut,
    /// No answer in time, or not tried after too many of those.
    Late,
    /// Rattle's build ran out of stack.
    Stack,
    Differ(Kind, String, String),
}

struct Both<'a> {
    project: &'a Project,
    sig: Signature,
    rattle: Harness,
    rustc: Option<Harness>,
    /// Whether the port has plain Rattle in it, which checks nothing at run time that the proof is to rule out.
    plain: bool,
    /// The `requires` clauses of the function.
    requires: Vec<String>,
}

/// Rattle's side. `auto` is its own build through Bazel, or else its compiler alone.
pub fn runner(name: &str, project: &Project) -> Result<PortRunner> {
    Ok(match (name, PortRunner::parse(name, project)?) {
        ("auto", PortRunner::Preview) => PortRunner::Unproved,
        (_, r) => r,
    })
}

/// Where the last result for a unit is kept.
pub fn last(unit: &Project) -> PathBuf {
    unit.state()
        .join(format!("last-stress-{}.json", unit.manifest.unit))
}

/// The port's programs, which serve every unit.
struct Builds {
    rattle: Harness,
    /// Or why there is none.
    rustc: Result<Harness, String>,
    watched: Option<Watched>,
}

/// Tries every unit of a project, or the one named.
pub fn stress(project: &Project, unit: Option<&str>, look: Look) -> Result<Report> {
    if matches!(look.runner, PortRunner::Preview) {
        bail!(
            "the preview is rustc's build, which this compares with Rattle's: use --runner rattle or unproved. \
             `rattle-anything toolchain install` gets Rattle's compiler"
        );
    }
    let fingerprint = crate::evidence::fingerprint(project)?;
    let views = project.views(unit)?;
    let first = &views[0];
    let rattle = runners::port(first, look.runner)?;
    let rustc = runners::port(first, &PortRunner::Preview).map_err(|e| format!("{e:#}"));
    let watched = if rustc.is_ok() && look.count > 0 {
        runners::port_watched(first).ok()
    } else {
        None
    };
    let builds = Builds {
        rattle,
        rustc,
        watched,
    };
    let mut reports: Vec<Report> = Vec::new();
    for some in views.chunks(UNITS) {
        let done: Vec<Result<Report>> = std::thread::scope(|s| {
            let jobs: Vec<_> = some
                .iter()
                .map(|v| s.spawn(|| one(v, &builds, look, &fingerprint)))
                .collect();
            jobs.into_iter()
                .map(|j| j.join().unwrap_or_else(|_| bail!("a check panicked")))
                .collect()
        });
        for r in done {
            reports.push(r?);
        }
    }
    if reports.len() == 1 {
        return Ok(reports.remove(0));
    }
    let mut text = String::new();
    let mut units = serde_json::Map::new();
    let ok = reports.iter().all(|r| r.ok);
    for (v, r) in views.iter().zip(reports) {
        let _ = writeln!(text, "{}", r.text);
        units.insert(v.manifest.unit.clone(), r.json);
    }
    Ok(Report {
        ok,
        text,
        json: json!({"units": units}),
    })
}

fn one(project: &Project, builds: &Builds, look: Look, fingerprint: &str) -> Result<Report> {
    let Look {
        count,
        seed,
        given,
        runner,
    } = look;
    let sig = project.sig()?;
    let name = project.manifest.unit.clone();
    let mine = |h: &Harness| {
        let mut h = patient(h.clone());
        h.prelude = project.unit_line();
        h
    };
    let both = Both {
        plain: plain_rattle(project),
        requires: requires(project, &sig)?,
        project,
        sig,
        rattle: mine(&builds.rattle),
        rustc: builds.rustc.as_ref().ok().map(mine),
    };

    let mut all = both.inputs(count, seed, given)?;
    let mut reached = None;
    if let Some(w) = &builds.watched {
        reached = both.hunt(&mut all, seed, mine(&w.harness), w.map.clone());
    }
    let mut text = format!("# What the proofs of `{name}` leave out\n\n## Two compilers\n\n");
    let mut differences = Vec::new();
    let mut compared = 0;
    let mut left_out = 0;
    let mut late = 0;
    // The inputs that Rattle's build may get: where it has no checks, one outside the contract could do anything.
    let mut fine: Vec<Vec<Value>> = Vec::new();
    if let Err(why) = &builds.rustc {
        let _ = writeln!(
            text,
            "**Not compared:** rustc couldn't build the port.\n\n```text\n{}\n```",
            runner::tail(why, 12)
        );
        if both.plain && !both.requires.is_empty() {
            // Nothing says which of the others the contract allows.
            fine = check::load_cases(project)
                .map(|recs| {
                    recs.into_iter()
                        .filter(|r| matches!(r.expect, Outcome::Ok(_)))
                        .map(|r| r.args)
                        .collect()
                })
                .unwrap_or_default();
        } else {
            fine = all.clone();
        }
    } else {
        let mut groups: BTreeMap<Kind, Difference> = BTreeMap::new();
        for (args, pair) in all.iter().zip(both.run(&all)?) {
            match pair {
                Pair::LeftOut => {
                    left_out += 1;
                    continue;
                }
                Pair::Late => {
                    late += 1;
                    continue;
                }
                Pair::Same => compared += 1,
                Pair::Stack => {}
                Pair::Differ(kind, rattle, rustc) => {
                    compared += 1;
                    let d = both.difference(kind, args, rattle, rustc);
                    match groups.get_mut(&kind) {
                        None => {
                            groups.insert(kind, d);
                        }
                        Some(old) => {
                            let inputs = old.inputs + 1;
                            if size(&d.args) < size(&old.args) {
                                *old = d;
                            }
                            old.inputs = inputs;
                        }
                    }
                    continue;
                }
            }
            fine.push(args.clone());
        }
        differences = both.shrink(groups)?;
        text.push_str(&both.compared_text(compared, left_out, late, &differences));
        if let Some(r) = &reached {
            let _ = write!(text, "\n{r}");
        }
    }

    let stack = both.stack(fine, seed)?;
    text.push_str(&both.stack_text(&stack, runner));
    let json = json!({
        "fingerprint": fingerprint, "unit": name, "runner": runner.label(), "compared": compared, "left_out": left_out, "no_answer_in_time": late,
        "rustc_built": both.rustc.is_some(), "differences": differences, "stack": stack,
    });
    // For `trust`.
    std::fs::create_dir_all(project.state())?;
    std::fs::write(last(project), serde_json::to_string_pretty(&json)?)?;
    Ok(Report {
        ok: differences.is_empty(),
        text,
        json,
    })
}

/// Less patience than for a recording: thousands of inputs run here.
fn patient(mut h: Harness) -> Harness {
    h.case_timeout = LARGE.0;
    h.impatient = true;
    h.most_timeouts = HOPELESS;
    h.budget = Some(BUDGET);
    h
}

fn size(args: &[Value]) -> (usize, String) {
    let text = Value::Array(args.to_vec()).to_string();
    (text.len(), text)
}

fn plain_rattle(project: &Project) -> bool {
    crate::lint::files_under(&project.dir.join("src"))
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "rt"))
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .any(|t| {
            !source::inner_attrs(&t)
                .iter()
                .any(|a| a.contains("dialect(Rust)"))
        })
}

fn requires(project: &Project, sig: &Signature) -> Result<Vec<String>> {
    let src = std::fs::read_to_string(project.port_root()?)?;
    let Ok(f) = source::find_unit(&src, &sig.name) else {
        return Ok(vec![]);
    };
    Ok(f.clauses
        .iter()
        .filter(|c| c.keyword == "requires")
        .map(|c| source::collapse(&src[c.start..c.end]))
        .collect())
}

impl Both<'_> {
    fn inputs(&self, count: usize, seed: u64, given: Option<&Path>) -> Result<Vec<Vec<Value>>> {
        let project = self.project;
        let mut all = match given {
            Some(file) => check::given_inputs(&self.sig, project.is_program(), file)?,
            None => Vec::new(),
        };
        all.extend(
            check::load_cases(project)
                .map(|recs| recs.into_iter().map(|r| r.args).collect::<Vec<_>>())
                .unwrap_or_default(),
        );
        if project.is_program() {
            all.extend(inputs::program_inputs(
                crate::program::Shape::of(&self.sig),
                &project.manifest.original.args,
                count,
                seed,
            ));
        } else {
            let opts = check::gen_options(project);
            all.extend(inputs::edges_in_lists(&self.sig, &opts));
            all.extend(inputs::generate(&self.sig, count, seed, &opts));
        }
        let mut seen = std::collections::HashSet::new();
        all.retain(|a| seen.insert(Value::Array(a.clone()).to_string()));
        Ok(all)
    }

    /// Adds inputs that reach more of the port, and says which of its lines nothing reaches.
    fn hunt(
        &self,
        all: &mut Vec<Vec<Value>>,
        seed: u64,
        harness: Harness,
        map: Map,
    ) -> Option<String> {
        // As rustc read them, without the contracts.
        let files = crate::lint::files_under(&self.project.state().join("preview-watched/src"));
        let source = files.first().filter(|_| files.len() == 1);
        let mut explorer = Explorer::new(
            &self.sig,
            check::gen_options(self.project),
            seed,
            Reach::new(map, source.map(PathBuf::as_path)),
        );
        let start = Instant::now();
        let mut next = all.clone();
        let (mut quiet, mut late) = (0, 0);
        while !next.is_empty() && quiet < HUNT.1 && late < HOPELESS && start.elapsed() < HUNT.2 {
            let (said, notes) = runner::run_noting(&harness, &self.sig, &cases(&next)).ok()?;
            // A slow function: the other builds need the time.
            if said.len() < next.len() {
                break;
            }
            late += said
                .values()
                .filter(|o| matches!(o, Outcome::Timeout(_)))
                .count();
            let mut news = News::Nothing;
            for (i, args) in next.iter().enumerate() {
                let said = notes.get(&(i as u64 + 1)).map_or(&[][..], |n| n.as_slice());
                news = news.max(explorer.learn(args, said));
            }
            quiet = if news == News::Nothing { quiet + 1 } else { 0 };
            if self.project.is_program() {
                break;
            }
            next = explorer.next(HUNT.0);
            all.extend(next.iter().cloned());
        }
        source?;
        let root = self.project.port_root().ok()?;
        let file = root.file_name()?.to_string_lossy().into_owned();
        explorer.reach.text(&file)
    }

    /// Both builds' answers to each input, compared.
    fn run(&self, all: &[Vec<Value>]) -> Result<Vec<Pair>> {
        let rustc = self.rustc.as_ref().context("no rustc build")?;
        let cases = cases(all);
        let (theirs, ours) = if self.plain {
            let theirs = runner::run(rustc, &self.sig, &cases)?;
            let fine: Vec<Case> = cases
                .iter()
                .filter(|c| matches!(theirs.get(&c.id), Some(Outcome::Ok(_))))
                .map(|c| Case {
                    id: c.id,
                    args: c.args,
                })
                .collect();
            let ours = runner::run(&self.rattle, &self.sig, &fine)?;
            (theirs, ours)
        } else {
            std::thread::scope(|s| {
                let theirs = s.spawn(|| runner::run(rustc, &self.sig, &cases));
                let ours = runner::run(&self.rattle, &self.sig, &cases);
                let theirs = theirs
                    .join()
                    .unwrap_or_else(|_| bail!("running rustc's build panicked"));
                Ok::<_, anyhow::Error>((theirs?, ours?))
            })?
        };
        Ok(cases
            .iter()
            .map(|c| self.pair(ours.get(&c.id), theirs.get(&c.id)))
            .collect())
    }

    fn pair(&self, ours: Option<&Outcome>, theirs: Option<&Outcome>) -> Pair {
        let say = |o: &Outcome| o.describe(&self.sig);
        let nothing = || "not run, since Rattle's build has no check left there".to_string();
        match (ours, theirs) {
            (Some(Outcome::Abort(m)), _) if out_of_stack(m) => Pair::Stack,
            (_, Some(Outcome::Abort(m))) if out_of_stack(m) => Pair::LeftOut,
            (Some(Outcome::Ok(a)), Some(Outcome::Ok(b))) => {
                if wire::same(&self.sig.out_ty(), a, b) {
                    Pair::Same
                } else {
                    Pair::Differ(
                        Kind::Answer,
                        say(&Outcome::Ok(a.clone())),
                        say(&Outcome::Ok(b.clone())),
                    )
                }
            }
            (Some(a @ Outcome::Timeout(_)), Some(b @ Outcome::Ok(_))) => {
                Pair::Differ(Kind::Silent, say(a), say(b))
            }
            (Some(a), Some(b @ Outcome::Ok(_))) => Pair::Differ(Kind::Dies, say(a), say(b)),
            (Some(a @ Outcome::Ok(_)), Some(b @ Outcome::Abort(_))) => {
                Pair::Differ(Kind::Panics, say(a), say(b))
            }
            // Without a `requires` the proof is to rule out every panic.
            (None, Some(b @ Outcome::Abort(_))) if self.plain && self.requires.is_empty() => {
                Pair::Differ(Kind::Panics, nothing(), say(b))
            }
            (Some(Outcome::Abort(_)), Some(Outcome::Abort(_))) => Pair::Same,
            (_, None | Some(Outcome::Timeout(_))) => Pair::Late,
            (None, Some(Outcome::Ok(_))) => Pair::Late,
            _ => Pair::LeftOut,
        }
    }

    fn difference(&self, kind: Kind, args: &[Value], rattle: String, rustc: String) -> Difference {
        Difference {
            kind,
            inputs: 1,
            args: args.to_vec(),
            call: self.call(args),
            rattle,
            rustc,
        }
    }

    fn call(&self, args: &[Value]) -> String {
        format!("{}({})", self.sig.name, check::render_args(&self.sig, args))
    }

    /// The smallest input found for each kind of difference.
    fn shrink(&self, mut groups: BTreeMap<Kind, Difference>) -> Result<Vec<Difference>> {
        let start = Instant::now();
        for (kind, d) in &mut groups {
            // Waiting for no answer again and again takes too long.
            while *kind != Kind::Silent && start.elapsed() < SHRINK {
                let mut tries = Vec::new();
                for (i, p) in self.sig.params.iter().enumerate() {
                    for x in inputs::smaller(&p.ty, &d.args[i]) {
                        let mut less = d.args.clone();
                        less[i] = x;
                        tries.push(less);
                    }
                }
                if tries.is_empty() {
                    break;
                }
                let better =
                    tries
                        .iter()
                        .zip(self.run(&tries)?)
                        .find_map(|(args, pair)| match pair {
                            Pair::Differ(k, a, b) if k == *kind => {
                                Some(self.difference(k, args, a, b))
                            }
                            _ => None,
                        });
                let Some(better) = better else { break };
                let inputs = d.inputs;
                *d = better;
                d.inputs = inputs;
            }
        }
        Ok(groups.into_values().collect())
    }

    fn compared_text(
        &self,
        compared: usize,
        left_out: usize,
        late: usize,
        found: &[Difference],
    ) -> String {
        let mut text = String::new();
        if compared == 0 {
            text.push_str("**Nothing was compared:** no input got an answer from both builds.\n");
        } else if found.is_empty() {
            let _ = writeln!(
                text,
                "Rattle's build of the port and rustc's gave the same answer to all {compared} inputs."
            );
        } else {
            let n: usize = found.iter().map(|d| d.inputs).sum();
            let _ = writeln!(
                text,
                "**Rattle's build of the port and rustc's differ** on {n} of {compared} inputs."
            );
        }
        if left_out > 0 {
            let _ = writeln!(
                text,
                "\n{left_out} more inputs weren't compared. {}",
                if self.requires.is_empty() {
                    "rustc's build has no answer there."
                } else {
                    "rustc's build panics there, where the contract's `requires` has to leave them out."
                }
            );
        }
        if late > 0 {
            let _ = writeln!(
                text,
                "\n{late} more inputs got no answer in the time that this gives them."
            );
        }
        for d in found {
            let _ = writeln!(
                text,
                "\n### {}\n\n- `{}`\n- Rattle: {}\n- rustc: {}\n- {} of the inputs tried {} this.",
                d.kind.title(),
                short(&d.call),
                short(&d.rattle),
                short(&d.rustc),
                d.inputs,
                if d.inputs == 1 { "does" } else { "do" }
            );
        }
        if found.iter().any(|d| d.kind != Kind::Panics) {
            text.push_str(
                "\nOne source, two meanings. The proof is about what Rattle's compiler read, so if you read the source \
                 as rustc does, it proves something else. It can be a mistake in Rattle's front end, whose threat model \
                 lists some (`rattle/docs/THREAT_MODEL_DETAILS.md`), a method that Rattle's library has and Rust's \
                 doesn't, or what the preview strips. Write that line in another way, until both agree.\n",
            );
        }
        if found.iter().any(|d| d.kind == Kind::Panics) {
            text.push_str(if self.plain {
                "\nThe contract has no `requires` that leaves this input out, so the proof can't go through as it is, or \
                 Rattle's compiler reads the source in another way than rustc. `rattle-anything goals` says what is open.\n"
            } else {
                "\nIn the Rust dialect both should panic on the same inputs.\n"
            });
        }
        text
    }
}

fn cases(all: &[Vec<Value>]) -> Vec<Case<'_>> {
    all.iter()
        .enumerate()
        .map(|(i, args)| Case {
            id: i as u64 + 1,
            args,
        })
        .collect()
}

fn out_of_stack(why: &str) -> bool {
    why.starts_with("SIGTRAP") || why.contains("stack overflow") || why.contains("overflowed its")
}

fn short(s: &str) -> String {
    cut(s, 160)
}

fn brief(s: &str) -> String {
    cut(s, 60)
}

fn cut(s: &str, most: usize) -> String {
    if s.chars().count() <= most {
        return s.to_string();
    }
    s.chars().take(most).chain("...".chars()).collect()
}

// ---- the stack -------------------------------------------------------------------------------

/// How much stack Rattle's build takes.
#[derive(Default, Serialize)]
struct Stack {
    /// Why nothing was measured.
    not_measured: Option<&'static str>,
    /// The inputs that it was measured on.
    inputs: usize,
    /// The most that one of them took, in KB, on top of what the program has before.
    most_kb: u64,
    most_call: String,
    /// An argument that it grows with.
    grows: Option<Growth>,
    /// The largest size that each argument was grown to, if the stack didn't grow with it.
    flat: Vec<(String, u64)>,
}

#[derive(Clone, Serialize)]
struct Growth {
    param: String,
    /// What is counted: items, characters, or the number itself.
    unit: &'static str,
    bytes_each: f64,
    /// Whether an input ran out of stack, and not only would.
    seen: bool,
    /// About the smallest size that runs out.
    runs_out_at: u64,
    call: String,
}

enum Said {
    Answer,
    OutOfStack,
    /// It died otherwise, or took too long.
    Nothing,
}

/// The port's program, asked one input at a time, so that its stack can be read in between.
struct Probe {
    child: Child,
    stdin: ChildStdin,
    answers: Receiver<String>,
    /// What the stack held before the first input, in KB.
    before: u64,
}

impl Drop for Probe {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Probe {
    fn start(h: &Harness) -> Result<Probe> {
        let script = format!("ulimit -S -s {STACK} 2>/dev/null; exec \"$0\" \"$@\"");
        let mut cmd = Command::new("sh");
        cmd.args(["-c", &script, &h.program])
            .args(&h.args)
            .env("RUST_BACKTRACE", "0")
            .envs(h.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(cwd) = &h.cwd {
            cmd.current_dir(cwd);
        }
        let mut child = cmd.spawn().context("starting the port's program")?;
        let mut stdin = child.stdin.take().unwrap();
        let out = child.stdout.take().unwrap();
        let (send, answers) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines() {
                let Ok(line) = line else { break };
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        if let Some(p) = &h.prelude {
            stdin.write_all(p.as_bytes())?;
        }
        let mut probe = Probe {
            child,
            stdin,
            answers,
            before: 0,
        };
        let first = probe.answers.recv_timeout(Duration::from_secs(30));
        if !first.is_ok_and(|l| l.starts_with("ready")) {
            bail!("the port's program didn't start");
        }
        probe.before = probe.stack().unwrap_or(0);
        Ok(probe)
    }

    /// The part of the program's stack that it ever touched, in KB. Linux only.
    fn stack(&self) -> Option<u64> {
        let maps = std::fs::read_to_string(format!("/proc/{}/smaps", self.child.id())).ok()?;
        maps[maps.find("[stack]")?..]
            .lines()
            .find_map(|l| l.strip_prefix("Rss:"))?
            .trim()
            .strip_suffix("kB")?
            .trim()
            .parse()
            .ok()
    }

    fn ask(&mut self, line: &str, limit: Duration) -> Said {
        // It may die before it has read all of it.
        let sent = self.stdin.write_all(line.as_bytes()).is_ok();
        let start = Instant::now();
        loop {
            if !sent {
                break;
            }
            match self
                .answers
                .recv_timeout(limit.saturating_sub(start.elapsed()))
            {
                Ok(l) if l.split('\t').nth(1) == Some("note") => {}
                Ok(_) => return Said::Answer,
                Err(RecvTimeoutError::Timeout) => return Said::Nothing,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            // SIGTRAP is Rattle's own. A Rust program says so and aborts, which isn't told from a panic here.
            if self.child.wait().is_ok_and(|s| s.signal() == Some(5)) {
                return Said::OutOfStack;
            }
        }
        Said::Nothing
    }
}

impl Both<'_> {
    fn line(&self, args: &[Value]) -> Result<String> {
        let mut line = "1".to_string();
        for (p, a) in self.sig.params.iter().zip(args) {
            line.push('\t');
            line.push_str(&wire::encode(&p.ty, a)?);
        }
        line.push('\n');
        Ok(line)
    }

    fn stack(&self, mut all: Vec<Vec<Value>>, seed: u64) -> Result<Stack> {
        let mut out = Stack::default();
        if all.is_empty() {
            out.not_measured = Some("no input got an answer");
            return Ok(out);
        }
        let mut probe = Probe::start(&self.rattle)?;
        if probe.stack().is_none() {
            out.not_measured = Some("only Linux says how much stack a program used");
            return Ok(out);
        }
        // From small to large. Each that goes deeper than all before it is kept, and grown into deeper ones.
        all.sort_by_cached_key(|a| size(a).0);
        // The largest too, since one without items can't be made longer.
        let mut deepest: Vec<Vec<Value>> = vec![all[0].clone(), all[all.len() - 1].clone()];
        let mut runs_out: Option<Vec<Value>> = None;
        let mut rng = Rng::new(seed ^ 0x57ac);
        let opts = check::gen_options(self.project);
        let start = Instant::now();
        let mut next = all;
        let mut late = 0;
        for round in 0.. {
            for args in &next {
                if start.elapsed() > LARGE.1 || late == HOPELESS {
                    break;
                }
                match probe.ask(&self.line(args)?, LARGE.0) {
                    Said::Answer => {
                        out.inputs += 1;
                        let kb = probe.stack().unwrap_or(0).saturating_sub(probe.before);
                        if kb > out.most_kb {
                            out.most_kb = kb;
                            out.most_call = self.call(args);
                            deepest.push(args.clone());
                        }
                        continue;
                    }
                    Said::OutOfStack => {
                        out.inputs += 1;
                        runs_out.get_or_insert_with(|| args.clone());
                    }
                    Said::Nothing => late += 1,
                }
                probe = Probe::start(&self.rattle)?;
            }
            if round == 8
                || late == HOPELESS
                || start.elapsed() > LARGE.1
                || self.sig.params.is_empty()
                || self.project.is_program()
            {
                break;
            }
            let from = deepest.len().saturating_sub(6);
            next = (0..200)
                .map(|_| {
                    let n = (deepest.len() - from) as u64;
                    let i = from + rng.below(n) as usize;
                    inputs::grow(&self.sig, &deepest, i, &mut rng, &opts)
                })
                .collect();
            next = self.allowed(next)?;
        }
        if let Some(args) = runs_out {
            out.most_kb = STACK;
            out.most_call = self.call(&args);
        }
        self.scale(&mut out, &deepest)?;
        Ok(out)
    }

    /// Those that the contract seems to allow: rustc's build, which checks what a proof would rule out, answers.
    fn allowed(&self, all: Vec<Vec<Value>>) -> Result<Vec<Vec<Value>>> {
        if !self.plain {
            return Ok(all);
        }
        let Some(rustc) = &self.rustc else {
            return Ok(if self.requires.is_empty() {
                all
            } else {
                vec![]
            });
        };
        let mut h = rustc.clone();
        // It may take more stack than Rattle's build does.
        h.args.splice(
            0..0,
            [
                "-c".to_string(),
                "ulimit -s unlimited 2>/dev/null; exec \"$0\" \"$@\"".to_string(),
                std::mem::replace(&mut h.program, "sh".to_string()),
            ],
        );
        h.case_timeout = LARGE.0;
        let said = runner::run(&h, &self.sig, &cases(&all))?;
        let mut id = 0;
        Ok(all
            .into_iter()
            .filter(|_| {
                id += 1;
                match said.get(&id) {
                    Some(Outcome::Ok(_)) => true,
                    Some(Outcome::Abort(m)) => out_of_stack(m),
                    _ => false,
                }
            })
            .collect())
    }

    /// Whether the stack grows with an argument, and when it runs out.
    fn scale(&self, out: &mut Stack, deepest: &[Vec<Value>]) -> Result<()> {
        let start = Instant::now();
        let mut flat: BTreeMap<usize, u64> = BTreeMap::new();
        let bases: Vec<&Vec<Value>> = deepest.iter().rev().take(5).collect();
        let mut best: Option<(Growth, usize, Vec<Value>, u64, u64)> = None;
        for base in &bases {
            for (i, p) in self.sig.params.iter().enumerate() {
                let Some(unit) = unit(&p.ty) else { continue };
                // How large, and how much stack that took.
                let mut seen: Vec<(u64, u64)> = Vec::new();
                let mut probe = Probe::start(&self.rattle)?;
                for n in SIZES {
                    if start.elapsed() > LARGE.1 {
                        break;
                    }
                    let Some(args) = scaled(base, i, &p.ty, n) else {
                        break;
                    };
                    if self.allowed(vec![args.clone()])?.is_empty() {
                        break;
                    }
                    match probe.ask(&self.line(&args)?, LARGE.0) {
                        Said::Answer => {
                            let kb = probe.stack().unwrap_or(0).saturating_sub(probe.before);
                            seen.push((n, kb));
                            let most = flat.entry(i).or_default();
                            *most = n.max(*most);
                        }
                        Said::OutOfStack => {
                            let good = seen.last().map_or((0, 0), |s| *s);
                            let g = Growth {
                                param: p.name.clone(),
                                unit,
                                bytes_each: 0.0,
                                seen: true,
                                runs_out_at: n,
                                call: self.call(&args),
                            };
                            if best
                                .as_ref()
                                .is_none_or(|b| !b.0.seen || n < b.0.runs_out_at)
                            {
                                best = Some((g, i, base.to_vec(), good.0, good.1));
                            }
                            break;
                        }
                        Said::Nothing => break,
                    }
                }
                let (Some(a), Some(b)) = (seen.first(), seen.last()) else {
                    continue;
                };
                if b.1 > a.1 + NOISE && best.is_none() {
                    let each = (b.1 - a.1) as f64 * 1024.0 / (b.0 - a.0) as f64;
                    let g = Growth {
                        param: p.name.clone(),
                        unit,
                        bytes_each: each,
                        seen: false,
                        runs_out_at: b.0 + ((STACK - b.1.min(STACK)) as f64 * 1024.0 / each) as u64,
                        call: String::new(),
                    };
                    best = Some((g, i, base.to_vec(), b.0, b.1));
                }
            }
        }
        let growing = best.as_ref().map(|b| b.1);
        if let Some((mut g, i, base, mut good, _)) = best {
            // Closer to the smallest size that runs out, to one part in a hundred.
            while g.seen && g.runs_out_at - good > (g.runs_out_at / 100).max(1) {
                let n = good + (g.runs_out_at - good) / 2;
                let Some(args) = scaled(&base, i, &self.sig.params[i].ty, n) else {
                    break;
                };
                let mut probe = Probe::start(&self.rattle)?;
                match probe.ask(&self.line(&args)?, LARGE.0) {
                    Said::OutOfStack => {
                        g.runs_out_at = n;
                        g.call = self.call(&args);
                    }
                    Said::Answer => {
                        good = n;
                        let kb = probe.stack().unwrap_or(0).saturating_sub(probe.before);
                        g.bytes_each = kb as f64 * 1024.0 / n as f64;
                    }
                    Said::Nothing => break,
                }
            }
            if g.bytes_each == 0.0 {
                g.bytes_each = STACK as f64 * 1024.0 / g.runs_out_at.max(1) as f64;
            }
            out.grows = Some(g);
        }
        out.flat = flat
            .into_iter()
            .filter(|(i, _)| Some(*i) != growing)
            .map(|(i, n)| (self.sig.params[i].name.clone(), n))
            .collect();
        Ok(())
    }

    fn stack_text(&self, s: &Stack, runner: &PortRunner) -> String {
        let mut text = "\n## Stack\n\n".to_string();
        if let Some(why) = s.not_measured {
            let _ = writeln!(text, "**Not measured:** {why}.");
            return text;
        }
        let kb = |n: u64| {
            if n < 1024 {
                format!("{n} KB")
            } else {
                format!("{:.1} MB", n as f64 / 1024.0)
            }
        };
        if s.most_kb >= STACK {
            let _ = writeln!(
                text,
                "**It ran out of stack** on `{}`, and died.",
                brief(&s.most_call)
            );
        } else if s.most_kb == 0 {
            let _ = writeln!(
                text,
                "None of {} inputs took more than the program has in use anyway. Linux gives a program 8 MB.",
                s.inputs
            );
        } else {
            let _ = writeln!(
                text,
                "The most that one of {} inputs took is {} of the 8 MB that Linux gives a program: `{}`",
                s.inputs,
                kb(s.most_kb),
                brief(&s.most_call)
            );
        }
        if let Some(g) = &s.grows {
            let at = thousands(rounded(g.runs_out_at));
            let of = |n: &str| match g.unit {
                "" => format!("with `{}` at {n}", g.param),
                u => format!("with {n} {u} in `{}`", g.param),
            };
            let _ = writeln!(
                text,
                "\n**It grows with `{}`,** by about {} bytes {}. {}",
                g.param,
                rounded(g.bytes_each.max(1.0).round() as u64),
                match g.unit {
                    "" => "each time that goes up by one".to_string(),
                    u => format!("for each of its {u}"),
                },
                if g.seen {
                    format!(
                        "**It runs out {}, and the program dies.** No proof rules that out: in Rattle, a program that \
                         runs out of stack meets any contract.",
                        of(&format!("about {at}"))
                    )
                } else {
                    format!(
                        "At that rate it would run out {}.",
                        of(&format!("about {at}"))
                    )
                }
            );
            if !self.requires.is_empty() {
                let _ = writeln!(
                    text,
                    "\nThat matters if the contract allows it, which says: {}.",
                    self.requires
                        .iter()
                        .map(|r| format!("`{r}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            }
            text.push_str(
                "\nThe usual cause is a function that calls itself for each item. A loop, or a list of what is left to \
                 do, takes no stack. Or leave such inputs out with a `requires`.\n",
            );
        }
        if !s.flat.is_empty() {
            let list: Vec<String> = s
                .flat
                .iter()
                .map(|(p, n)| format!("`{p}` up to {}", thousands(*n)))
                .collect();
            let _ = writeln!(text, "\nIt doesn't grow with {}.", list.join(", "));
        }
        let _ = writeln!(
            text,
            "\nThis is for the build by the runner {}. Another build can take more or less.",
            runner.label()
        );
        text
    }
}

/// What the size of a value of this type counts, or None if it has none.
fn unit(ty: &Ty) -> Option<&'static str> {
    match ty {
        Ty::Ref(t) | Ty::Var { stands: t, .. } | Ty::Option(t) => unit(t),
        Ty::Int(_) => Some(""),
        Ty::Str { .. } => Some("characters"),
        Ty::List { .. } => Some("items"),
        _ => None,
    }
}

/// The input with argument `i` grown to `n`: that number, or its items or characters repeated.
fn scaled(args: &[Value], i: usize, ty: &Ty, n: u64) -> Option<Vec<Value>> {
    let mut args = args.to_vec();
    args[i] = grown(ty, &args[i], n)?;
    Some(args)
}

fn grown(ty: &Ty, v: &Value, n: u64) -> Option<Value> {
    match (ty, v) {
        (Ty::Ref(t) | Ty::Var { stands: t, .. } | Ty::Option(t), v) => grown(t, v, n),
        (Ty::Int(k), Value::Number(_)) => fits(*k, n).then(|| Value::from(n)),
        (Ty::Str { .. }, Value::String(s)) if !s.is_empty() => {
            Some(Value::String(s.chars().cycle().take(n as usize).collect()))
        }
        (Ty::List { .. }, Value::Array(items)) if !items.is_empty() => Some(Value::Array(
            items.iter().cycle().take(n as usize).cloned().collect(),
        )),
        _ => None,
    }
}

fn fits(k: IntKind, n: u64) -> bool {
    inputs::int_edges(k).iter().any(|e| *e >= n as i128)
}

/// To two digits, since it is a measurement.
fn rounded(n: u64) -> u64 {
    let mut unit = 1;
    while n / unit >= 100 {
        unit *= 10;
    }
    n / unit * unit
}

/// `261,812` as `260,000`.
pub fn about(n: u64) -> String {
    thousands(rounded(n))
}

fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_grow_to_a_size() {
        let sig = Signature::parse("fn f(a: &[u8], s: &str, n: u16, b: bool) -> u8").unwrap();
        let args = [json!([1, 2]), json!("é("), json!(3), json!(true)];
        let get = |i: usize, n: u64| grown(&sig.params[i].ty, &args[i], n);
        assert_eq!(get(0, 5), Some(json!([1, 2, 1, 2, 1])));
        assert_eq!(get(1, 3), Some(json!("é(é")));
        assert_eq!(get(2, 4000), Some(json!(4000)));
        assert_eq!(get(2, 256_000), None);
        assert_eq!(get(3, 10), None);
        assert_eq!(grown(&sig.params[0].ty, &json!([]), 10), None);
    }

    #[test]
    fn numbers_read_well() {
        assert_eq!(thousands(rounded(32_781)), "32,000");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_000_000), "1,000,000");
        assert_eq!(rounded(7), 7);
    }
}
