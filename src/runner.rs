//! Runs a harness over cases. A Rattle panic kills the process, so when a harness dies the case
//! that had no response is marked as an abort and the harness is restarted after it.

use crate::sig::Signature;
use crate::wire;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    /// Returned this value.
    Ok(Value),
    /// Raised an exception or returned an error.
    Err(String),
    /// Returned a value that doesn't fit the Rattle type.
    Range(String),
    /// The process died on this case: a panic, a stack overflow or a signal.
    Abort(String),
    /// No answer within the time limit.
    Timeout(String),
}

impl Outcome {
    pub fn is_failure(&self) -> bool {
        matches!(self, Outcome::Err(_) | Outcome::Abort(_))
    }

    pub fn describe(&self, sig: &Signature) -> String {
        match self {
            Outcome::Ok(v) => wire::render(&sig.out_ty(), v),
            Outcome::Err(m) => format!("error ({m})"),
            Outcome::Range(m) => format!("a value outside the type ({m})"),
            Outcome::Abort(m) => format!("abort ({m})"),
            Outcome::Timeout(m) => format!("timeout ({m})"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Harness {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    /// How long a harness may go without answering before its current case times out.
    pub case_timeout: Duration,
    /// A line sent before the cases each time the harness starts: `#unit NAME` for a
    /// harness that serves several units.
    pub prelude: Option<String>,
    /// An original may loop forever on many inputs. After a few of those it gets less time for
    /// each, though always several times what its slowest answer took.
    pub impatient: bool,
    /// After so many cases without an answer, the rest are left out.
    pub most_timeouts: usize,
    /// How long all of the cases may take. Those that are left then get no outcome.
    pub budget: Option<Duration>,
    /// Cases that the program has to answer: when it dies or hangs on one, the rest is left out. That is
    /// enough to tell that a mutant is wrong, and one that runs wild would do it on each case.
    pub must_answer: HashSet<u64>,
    /// Set for the program, on top of this one's environment.
    pub env: Vec<(String, String)>,
}

/// How many timeouts an impatient harness waits out in full.
const PATIENCE: usize = 3;

impl Harness {
    pub fn new(program: impl Into<String>, args: Vec<String>) -> Harness {
        Harness {
            program: program.into(),
            args,
            cwd: None,
            case_timeout: Duration::from_secs(10),
            prelude: None,
            impatient: false,
            most_timeouts: usize::MAX,
            budget: None,
            must_answer: HashSet::new(),
            env: Vec::new(),
        }
    }

    /// The same program with at most 4 GB to use, so that one gone wrong can't take all of the machine's.
    #[cfg(unix)]
    pub fn with_little_memory(mut self) -> Harness {
        let script = "ulimit -v 4194304; exec \"$0\" \"$@\"";
        let program = std::mem::replace(&mut self.program, "sh".into());
        self.args
            .splice(0..0, ["-c".into(), script.into(), program]);
        self
    }

    #[cfg(not(unix))]
    pub fn with_little_memory(self) -> Harness {
        self
    }

    /// How long the next case may take, after so many timeouts and with answers that took up to
    /// `slowest`.
    fn limit(&self, timeouts: usize, slowest: Duration) -> Duration {
        if self.impatient && timeouts >= PATIENCE {
            self.case_timeout
                .min((slowest * 5).max(Duration::from_secs(1)))
        } else {
            self.case_timeout
        }
    }

    pub fn display(&self) -> String {
        let mut s = self.program.clone();
        for a in &self.args {
            s.push(' ');
            if a.contains(' ') || a.contains('{') {
                s.push_str(&format!("'{a}'"));
            } else {
                s.push_str(a);
            }
        }
        s
    }
}

pub struct Case<'a> {
    pub id: u64,
    pub args: &'a [Value],
}

pub fn run(h: &Harness, sig: &Signature, cases: &[Case]) -> Result<HashMap<u64, Outcome>> {
    Ok(run_noting(h, sig, cases)?.0)
}

/// What a harness said about each case besides its answer: `note` lines, and the last of its error output
/// when it died on the case, after `stderr|`.
pub type Notes = HashMap<u64, Vec<String>>;

pub fn run_noting(
    h: &Harness,
    sig: &Signature,
    cases: &[Case],
) -> Result<(HashMap<u64, Outcome>, Notes)> {
    let mut notes = Notes::new();
    let mut results = HashMap::new();
    let out_ty = sig.out_ty();
    let mut lines = Vec::with_capacity(cases.len());
    for c in cases {
        let mut line = c.id.to_string();
        for (p, a) in sig.params.iter().zip(c.args) {
            line.push('\t');
            line.push_str(&wire::encode(&p.ty, a)?);
        }
        line.push('\n');
        lines.push(line);
    }
    let mut next = 0;
    let mut restarts = 0usize;
    let mut timeouts = 0usize;
    let mut slowest = Duration::ZERO;
    let until = h.budget.map(|b| Instant::now() + b);
    while next < cases.len() {
        let batch = &cases[next..];
        let input: String = h.prelude.clone().unwrap_or_default() + &lines[next..].concat();
        let limit = h.limit(timeouts, slowest);
        let run = spawn_once(h, input, limit, until)?;
        slowest = slowest.max(run.slowest);
        if !run.ready {
            // The harness's own words, when it knows what's wrong.
            if let Some(why) = run
                .stderr
                .lines()
                .find_map(|l| l.strip_prefix("rattle-anything: "))
            {
                bail!("{why}");
            }
            bail!(
                "the harness didn't start (`{}`), exit {}.\n{}",
                h.display(),
                run.status,
                tail(&run.stderr, 40)
            );
        }
        for line in &run.lines {
            let mut parts = line.splitn(3, '\t');
            let (Some(id), Some(status), payload) = (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let Ok(id) = id.parse::<u64>() else { continue };
            let payload = payload.unwrap_or("");
            if status == "note" {
                notes.entry(id).or_default().push(unhex_text(payload));
                continue;
            }
            let outcome = match status {
                "ok" => match wire::decode(&out_ty, payload) {
                    Ok(v) => Outcome::Ok(v),
                    Err(e) => Outcome::Range(format!("unreadable result `{payload}`: {e}")),
                },
                "err" => Outcome::Err(unhex_text(payload)),
                "range" => Outcome::Range(unhex_text(payload)),
                other => Outcome::Range(format!("unknown status `{other}`")),
            };
            results.insert(id, outcome);
        }
        if run.cut {
            break;
        }
        match batch.iter().position(|c| !results.contains_key(&c.id)) {
            None => break,
            Some(pos) => {
                let id = batch[pos].id;
                let why = if run.timed_out {
                    timeouts += 1;
                    if h.impatient && timeouts == 1 {
                        eprintln!(
                            "`{}` gave no answer in {}s on ({}). Going on with the other inputs.",
                            sig.name,
                            limit.as_secs(),
                            crate::check::render_args(sig, batch[pos].args)
                        );
                    }
                    Outcome::Timeout(format!("no answer in {}s", limit.as_secs()))
                } else {
                    notes
                        .entry(id)
                        .or_default()
                        .push(format!("stderr|{}", tail(&run.stderr, 60)));
                    Outcome::Abort(describe_exit(&run))
                };
                results.insert(id, why);
                if h.must_answer.contains(&id) || timeouts >= h.most_timeouts {
                    break;
                }
                next += pos + 1;
                restarts += 1;
                if restarts > 10_000 {
                    bail!("the harness died more than 10,000 times");
                }
            }
        }
    }
    Ok((results, notes))
}

struct RunOnce {
    lines: Vec<String>,
    stderr: String,
    status: String,
    signal: Option<i32>,
    code: Option<i32>,
    ready: bool,
    timed_out: bool,
    /// Stopped because the time for all of the cases was up.
    cut: bool,
    /// The longest wait for an answer that came.
    slowest: Duration,
}

fn spawn_once(
    h: &Harness,
    input: String,
    case_limit: Duration,
    until: Option<Instant>,
) -> Result<RunOnce> {
    let mut cmd = Command::new(&h.program);
    cmd.args(&h.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("PYTHONIOENCODING", "utf-8")
        .env("RUST_BACKTRACE", "0")
        .envs(h.env.iter().map(|(k, v)| (k, v)));
    if let Some(cwd) = &h.cwd {
        cmd.current_dir(cwd);
    }
    let mut child: Child = cmd
        .spawn()
        .with_context(|| format!("starting `{}`", h.display()))?;
    let mut stdin = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(input.as_bytes());
    });
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let ready = Arc::new(Mutex::new(false));
    let progress = Arc::new(Mutex::new(Instant::now()));
    let slowest = Arc::new(Mutex::new(Duration::ZERO));
    let stdout = child.stdout.take().unwrap();
    let reader = {
        let slowest = slowest.clone();
        let (lines, ready, progress) = (lines.clone(), ready.clone(), progress.clone());
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let waited = std::mem::replace(&mut *progress.lock().unwrap(), Instant::now());
                if line == "ready" || line.starts_with("ready\t") {
                    *ready.lock().unwrap() = true;
                    continue;
                }
                let mut slowest = slowest.lock().unwrap();
                *slowest = slowest.max(waited.elapsed());
                lines.lock().unwrap().push(line);
            }
        })
    };
    let mut stderr_pipe = child.stderr.take().unwrap();
    let err_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 8192];
        while let Ok(n) = stderr_pipe.read(&mut chunk) {
            if n == 0 {
                break;
            }
            if buf.len() < 256 * 1024 {
                buf.extend_from_slice(&chunk[..n]);
            }
        }
        String::from_utf8_lossy(&buf).into_owned()
    });
    // Starting can take longer than a case: an interpreter loads, or a binary is first paged in.
    let start_limit = h.case_timeout.max(Duration::from_secs(30));
    let mut timed_out = false;
    let mut cut = false;
    let began = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break s;
        }
        let quiet = progress.lock().unwrap().elapsed();
        let limit = if *ready.lock().unwrap() {
            case_limit
        } else {
            start_limit
        };
        let is_ready = *ready.lock().unwrap();
        cut = is_ready && until.is_some_and(|u| Instant::now() > u);
        if quiet > limit || cut {
            timed_out = !cut;
            let _ = child.kill();
            break child.wait()?;
        }
        // One that dies on its first case is soon gone, and there can be hundreds of those.
        let young = began.elapsed() < Duration::from_millis(50);
        std::thread::sleep(Duration::from_millis(if young { 1 } else { 5 }));
    };
    let _ = writer.join();
    let _ = reader.join();
    let stderr = err_reader.join().unwrap_or_default();
    let lines = std::mem::take(&mut *lines.lock().unwrap());
    let ready = *ready.lock().unwrap();
    let slowest = *slowest.lock().unwrap();
    #[cfg(unix)]
    let signal = {
        use std::os::unix::process::ExitStatusExt;
        status.signal()
    };
    #[cfg(not(unix))]
    let signal = None;
    Ok(RunOnce {
        lines,
        stderr,
        status: status.to_string(),
        signal,
        code: status.code(),
        ready,
        timed_out,
        cut,
        slowest,
    })
}

fn describe_exit(r: &RunOnce) -> String {
    let what = match (r.signal, r.code) {
        (Some(4), _) => "SIGILL, how a Rattle panic ends".to_string(),
        (Some(5), _) => "SIGTRAP, how Rattle reports a stack overflow".to_string(),
        (Some(6), _) => "SIGABRT".to_string(),
        (Some(11), _) => "SIGSEGV".to_string(),
        (Some(s), _) => format!("signal {s}"),
        (None, Some(101)) => "a Rust panic".to_string(),
        (None, Some(c)) => format!("exit {c}"),
        (None, None) => r.status.clone(),
    };
    let last = r
        .stderr
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty() && !l.contains("RUST_BACKTRACE"))
        .map(|l| l.trim().chars().take(160).collect::<String>());
    match last {
        Some(l) => format!("{what}: {l}"),
        None => what,
    }
}

fn unhex_text(s: &str) -> String {
    match wire::unhex(s) {
        Ok(b) => String::from_utf8_lossy(&b).into_owned(),
        Err(_) => s.to_string(),
    }
}

pub fn tail(s: &str, n: usize) -> String {
    let lines: Vec<&str> = s.lines().collect();
    let start = lines.len().saturating_sub(n);
    lines[start..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_timeouts_get_less_time_but_slow_answers_enough() {
        let s = Duration::from_secs;
        let mut h = Harness::new("x", vec![]);
        assert_eq!(h.limit(50, s(0)), s(10));
        h.impatient = true;
        assert_eq!(h.limit(PATIENCE - 1, s(0)), s(10));
        assert_eq!(h.limit(PATIENCE, Duration::from_millis(3)), s(1));
        assert_eq!(
            h.limit(PATIENCE, Duration::from_millis(900)).as_millis(),
            4500
        );
        assert_eq!(h.limit(PATIENCE, s(7)), s(10));
    }

    #[cfg(unix)]
    #[test]
    fn one_case_without_an_answer_can_end_the_run() {
        // Answers the first case with its own argument, and then nothing.
        let script = "echo ready; read -r id; echo \"${id%%\t*}\tok\t${id##*\t}\"; sleep 20";
        let mut h = Harness::new("sh", vec!["-c".into(), script.into()]);
        h.case_timeout = Duration::from_millis(300);
        h.must_answer = HashSet::from([2]);
        let h = h.with_little_memory();
        let sig = Signature::parse("fn f(x: u32) -> u32").unwrap();
        let args = [Value::from(7u32)];
        let cases: Vec<Case> = (1..=4).map(|id| Case { id, args: &args }).collect();
        let got = run(&h, &sig, &cases).unwrap();
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(
            matches!(&got[&1], Outcome::Ok(v) if *v == args[0]),
            "{got:?}"
        );
        assert!(matches!(got[&2], Outcome::Timeout(_)), "{got:?}");
    }
}
