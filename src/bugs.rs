//! `bugs`: where the original itself goes wrong.
//!
//! A port that copies its original copies its mistakes too, and a recording takes what the original says for
//! the truth. Crashes show in a recording. A number that wrapped around, a read past the end of a list and an
//! answer that changes from run to run don't. So this runs the original on edge cases, random inputs and the
//! recorded ones, once as it is and once more in the opposite order and watched from inside where its language
//! allows that. It finds the smallest input for each thing that goes wrong. What the port should do there is for
//! the user to decide.

use crate::check::{self, CaseRec, Report};
use crate::domain;
use crate::inputs;
use crate::project::Project;
use crate::runner::{self, Case, Harness, Notes, Outcome};
use crate::runners;
use crate::sig::Signature;
use crate::source;
use crate::wire;
use anyhow::Result;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;
use std::path::Path;
use std::time::{Duration, Instant};

/// How long to look for smaller inputs, for all the problems of a function together.
const SHRINK: Duration = Duration::from_secs(15);
/// How long an input may take, and how many may take longer before the rest is left out.
const PATIENCE: (Duration, usize) = (Duration::from_secs(5), 20);
/// The same for the inputs that are only tried because they are smaller.
const SMALLER: (Duration, usize) = (Duration::from_secs(1), 3);

/// What went wrong, worst first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Memory,
    Undefined,
    Wraps,
    Hangs,
    Crashes,
    Unsteady,
    Changes,
    Misfit,
    /// It says no, on purpose.
    Refuses,
    /// An unsigned number wraps around, or a conversion cuts one off. Often meant, as in a hash.
    MayWrap,
}

impl Kind {
    fn title(self) -> &'static str {
        match self {
            Kind::Memory => "It reads or writes memory that isn't its own",
            Kind::Undefined => "It does something that C leaves undefined",
            Kind::Wraps => "A number gets too large and wraps around",
            Kind::Hangs => "It gives no answer in time",
            Kind::Crashes => "It crashes",
            Kind::Unsteady => "It doesn't always give the same answer",
            Kind::Changes => "It changes an argument, which the port's signature doesn't let it",
            Kind::Misfit => "Its answer doesn't fit the port's type",
            Kind::Refuses => "It refuses the input on purpose",
            Kind::MayWrap => "It cuts a number off, or lets it wrap around",
        }
    }

    fn meant(self) -> bool {
        matches!(self, Kind::Refuses | Kind::MayWrap)
    }

    /// The original answers here, so its answer is recorded as the right one.
    fn silent(self) -> bool {
        matches!(
            self,
            Kind::Memory
                | Kind::Undefined
                | Kind::Wraps
                | Kind::Unsteady
                | Kind::Changes
                | Kind::MayWrap
        )
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Problem {
    pub kind: Kind,
    /// The smallest input found, as a call, and what the original does with it.
    pub call: String,
    pub does: String,
    /// What was noted, in the words of whatever noted it.
    pub why: String,
    pub file: Option<String>,
    pub line: Option<usize>,
    pub code: Option<String>,
    /// How many of the tried inputs do this.
    pub inputs: usize,
    /// Whether the port's contract takes that input, where that is known.
    pub port_takes_it: Option<bool>,
    #[serde(skip)]
    answered: bool,
    #[serde(skip)]
    args: Vec<Value>,
}

/// One thing that went wrong on one input.
#[derive(Clone, Debug)]
struct Seen {
    kind: Kind,
    why: String,
    /// A file and a line.
    at: Option<(String, usize)>,
}

impl Seen {
    /// The same for every input that goes wrong in the same way.
    fn key(&self) -> (Kind, String) {
        let what = match &self.at {
            Some((f, l)) => format!("{f}:{l}"),
            None => {
                // The message without its numbers and quoted words.
                let mut out = String::new();
                let mut quoted = None;
                for c in self.why.chars() {
                    match quoted {
                        Some(q) => {
                            if c == q {
                                quoted = None;
                            }
                        }
                        None if c == '\'' || c == '"' || c == '`' => quoted = Some(c),
                        None if c.is_ascii_digit() || c == '-' => {}
                        None => out.push(c),
                    }
                }
                out
            }
        };
        (self.kind, what)
    }
}

/// The original as it is, and watched.
struct Original<'a> {
    project: &'a Project,
    sig: Signature,
    plain: Harness,
    watched: Harness,
    path: Option<String>,
}

pub struct Found {
    pub problems: Vec<Problem>,
    pub tried: usize,
    /// Inputs left out, since too many before them got no answer.
    pub untried: usize,
    /// What can't be seen here.
    pub blind: String,
}

pub fn bugs(project: &Project, count: usize, seed: u64, given: Option<&Path>) -> Result<Report> {
    let mut all = match given {
        Some(file) => check::given_inputs(&project.sig()?, project.is_program(), file)?,
        None => Vec::new(),
    };
    let recorded: Vec<Vec<Value>> = check::load_cases(project)
        .map(|recs| recs.into_iter().map(|r| r.args).collect())
        .unwrap_or_default();
    all.extend(recorded);
    let sig = project.sig()?;
    if project.is_program() {
        all.extend(inputs::program_inputs(
            crate::program::Shape::of(&sig),
            &project.manifest.original.args,
            count,
            seed,
        ));
    } else {
        let opts = check::gen_options(project);
        all.extend(inputs::edges_in_lists(&sig, &opts));
        // Other inputs than the recording's, which started from the same edges.
        all.extend(inputs::generate(&sig, count, seed, &opts));
        all.extend(inputs::generate(&sig, count, seed.wrapping_add(1), &opts));
    }
    let found = find(project, all)?;
    let name = &project.manifest.unit;
    let mut text = format!("# Where the original `{name}` itself goes wrong\n\n");
    let n = found.problems.iter().filter(|p| !p.kind.meant()).count();
    let _ = writeln!(
        text,
        "It ran on {} inputs{}. {}",
        found.tried,
        match found.untried {
            0 => String::new(),
            n => format!(
                " and not on {n} more, since {} got no answer in time",
                PATIENCE.1
            ),
        },
        match n {
            0 => "Nothing went wrong on any of them. Other inputs may still find something.".into(),
            1 => "One thing goes wrong.".to_string(),
            _ => format!("{n} things go wrong."),
        }
    );
    text.push_str(&list(&found.problems));
    if !found.problems.is_empty() {
        text.push_str(&decide(&found.problems, &project.manifest.original.lang));
    }
    if !found.blind.is_empty() {
        let _ = writeln!(text, "\n{}", found.blind);
    }
    Ok(Report {
        text,
        ok: true,
        json: json!({"unit": name, "tried": found.tried, "untried": found.untried, "problems": found.problems, "not_seen": found.blind}),
    })
}

/// What goes wrong on these inputs.
pub fn find(project: &Project, all: Vec<Vec<Value>>) -> Result<Found> {
    let sig = project.sig()?;
    let (watched, blind) = runners::watched(project)?;
    let original = Original {
        project,
        plain: runners::original(project)?,
        watched,
        path: project
            .original_path()
            .and_then(|p| std::fs::canonicalize(p).ok())
            .map(|p| p.display().to_string()),
        sig,
    };
    let mut once = HashSet::new();
    let all: Vec<Vec<Value>> = all
        .into_iter()
        .filter(|a| once.insert(Value::Array(a.clone()).to_string()))
        .collect();

    let mut groups: BTreeMap<(Kind, String), (Problem, Seen)> = BTreeMap::new();
    let mut untried = 0;
    let mut hung = HashSet::new();
    for (args, observed) in all.iter().zip(original.observe(&all, PATIENCE)?) {
        let Some((outcome, seen)) = observed else {
            untried += 1;
            continue;
        };
        if matches!(outcome, Outcome::Timeout(_)) {
            hung.insert(Value::Array(args.clone()).to_string());
        }
        let mut counted = HashSet::new();
        for s in seen {
            let key = s.key();
            if !counted.insert(key.clone()) {
                continue;
            }
            let p = original.problem(args, &outcome, &s);
            match groups.get_mut(&key) {
                None => {
                    groups.insert(key, (p, s));
                }
                Some((old, old_seen)) => {
                    let inputs = old.inputs + 1;
                    if size(&p.args) < size(&old.args) {
                        (*old, *old_seen) = (p, s);
                    }
                    old.inputs = inputs;
                }
            }
        }
    }
    original.shrink(&mut groups, hung)?;
    let mut problems: Vec<Problem> = groups.into_values().map(|(p, _)| p).collect();
    problems.sort_by_key(|p| (p.kind, usize::MAX - p.inputs));
    ask(project, &mut problems);
    Ok(Found {
        problems,
        tried: all.len() - untried,
        untried,
        blind,
    })
}

fn size(args: &[Value]) -> (usize, String) {
    let text = Value::Array(args.to_vec()).to_string();
    (text.len(), text)
}

impl Original<'_> {
    /// What the original does with each input, and what went wrong. None if it wasn't tried.
    #[allow(clippy::type_complexity)]
    fn observe(
        &self,
        all: &[Vec<Value>],
        (limit, most): (Duration, usize),
    ) -> Result<Vec<Option<(Outcome, Vec<Seen>)>>> {
        let patient = |h: &Harness| {
            let mut h = h.clone();
            // A program's harness has a limit of its own, which says what ran out of time.
            if !self.project.is_program() {
                h.case_timeout = limit;
            }
            h.most_timeouts = most;
            // It says so on the way when an input that the user may care about takes long.
            h.impatient = limit > SMALLER.0;
            h
        };
        let cases: Vec<Case> = all
            .iter()
            .enumerate()
            .map(|(i, a)| Case {
                id: i as u64 + 1,
                args: a,
            })
            .collect();
        let (mut first, notes) = runner::run_noting(&patient(&self.plain), &self.sig, &cases)?;
        let mut again: Vec<Case> = cases;
        // Once more would only wait again.
        again.retain(|c| !matches!(first.get(&c.id), Some(Outcome::Timeout(_)) | None));
        again.reverse();
        let (second, more) = runner::run_noting(&patient(&self.watched), &self.sig, &again)?;
        Ok((1..=all.len() as u64)
            .map(|id| {
                let outcome = first.remove(&id)?;
                let seen = self.seen(id, &outcome, second.get(&id), &notes, &more);
                Some((outcome, seen))
            })
            .collect())
    }

    fn seen(
        &self,
        id: u64,
        outcome: &Outcome,
        again: Option<&Outcome>,
        notes: &Notes,
        more: &Notes,
    ) -> Vec<Seen> {
        let mut out = Vec::new();
        let mut place = None;
        let mut crash = None;
        for note in [notes, more]
            .iter()
            .flat_map(|n| n.get(&id).into_iter().flatten())
        {
            let mut parts = note.splitn(3, '|');
            let kind = parts.next().unwrap_or("");
            if kind == "stderr" {
                let said = &note["stderr|".len()..];
                out.extend(self.sanitizer(said));
                if let Some((at, why)) = self.crash(said) {
                    place = at.or(place);
                    crash = Some(why);
                }
                continue;
            }
            let at = parts.next().and_then(|at| self.place(at));
            let why = parts.next().unwrap_or("").to_string();
            let kind = match kind {
                "at" => {
                    place = at.or(place);
                    continue;
                }
                "wrap" => Kind::Wraps,
                "unsigned" | "cut" => Kind::MayWrap,
                "changed" => {
                    let name = why.parse().ok().and_then(|i: usize| self.sig.params.get(i));
                    out.push(Seen {
                        kind: Kind::Changes,
                        why: format!("`{}`", name.map_or("?", |p| &p.name)),
                        at: None,
                    });
                    continue;
                }
                _ => continue,
            };
            out.push(Seen { kind, why, at });
        }
        // It broke a rule of its language first, so a crash after that is no other problem.
        let broke = out
            .iter()
            .any(|s| matches!(s.kind, Kind::Memory | Kind::Undefined));
        match outcome {
            Outcome::Timeout(why) => out.push(Seen {
                kind: Kind::Hangs,
                why: why.clone(),
                at: None,
            }),
            Outcome::Err(why) if why.starts_with("no exit within") => out.push(Seen {
                kind: Kind::Hangs,
                why: why.clone(),
                at: None,
            }),
            Outcome::Range(why) => out.push(Seen {
                kind: Kind::Misfit,
                why: why.clone(),
                at: None,
            }),
            Outcome::Err(why) | Outcome::Abort(why) if !broke => {
                let kind = if place.as_ref().is_some_and(|at| self.on_purpose(at)) {
                    Kind::Refuses
                } else {
                    Kind::Crashes
                };
                out.push(Seen {
                    kind,
                    why: crash.unwrap_or(why.clone()),
                    at: place,
                });
            }
            Outcome::Ok(_) if self.project.is_program() && crash.is_some() => out.push(Seen {
                kind: Kind::Crashes,
                why: crash.unwrap_or_default(),
                at: place,
            }),
            Outcome::Ok(a) if out.is_empty() => match again {
                Some(Outcome::Ok(b)) if wire::same(&self.sig.out_ty(), a, b) => {}
                None => {}
                Some(b) => out.push(Seen {
                    kind: Kind::Unsteady,
                    why: format!("another time it was {}", b.describe(&self.sig)),
                    at: None,
                }),
            },
            _ => {}
        }
        out
    }

    /// `path:line` with the path that the harness gave its copy turned back into the original's.
    fn place(&self, at: &str) -> Option<(String, usize)> {
        let (file, line) = at.rsplit_once(':')?;
        let line = line.parse().ok()?;
        let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
        let file = match &self.path {
            Some(p) if matches!(name, "original.go" | "original.rs") => p.as_str(),
            _ => file,
        };
        Some((file.to_string(), line))
    }

    /// What a C compiler's sanitizers say of the original, and not of the harness around it.
    fn sanitizer(&self, said: &str) -> Vec<Seen> {
        let mut out = Vec::new();
        let lines: Vec<&str> = said.lines().collect();
        for (i, l) in lines.iter().enumerate() {
            if let Some((at, why)) = l.split_once(": runtime error: ") {
                // file:line:column
                let at = at.rsplit_once(':').and_then(|(at, _)| self.place(at));
                if at.as_ref().is_some_and(|(f, _)| f.ends_with("/harness.c")) {
                    continue;
                }
                let kind = if why.starts_with("unsigned integer overflow")
                    || why.starts_with("implicit conversion")
                {
                    Kind::MayWrap
                } else if why.starts_with("signed integer overflow")
                    || why.starts_with("negation of")
                    || why.contains("outside the range of representable values")
                {
                    Kind::Wraps
                } else if why.starts_with("index ") || why.starts_with("load of address") {
                    Kind::Memory
                } else {
                    Kind::Undefined
                };
                out.push(Seen {
                    kind,
                    why: why.to_string(),
                    at,
                });
            } else if let Some((_, why)) = l.split_once("ERROR: AddressSanitizer: ") {
                let what = why.split([' ', ':']).next().unwrap_or(why);
                // The first frame that is the original's: `#1 0x55.. in largest /src/a.c:7:15`.
                let at = lines[i..]
                    .iter()
                    .take_while(|l| !l.trim().is_empty() || out.is_empty())
                    .filter(|l| l.trim_start().starts_with('#'))
                    .find_map(|l| {
                        let word = l.split_whitespace().last()?;
                        let mut parts = word.splitn(3, ':');
                        let (file, line) = (parts.next()?, parts.next()?);
                        (Some(file) == self.path.as_deref())
                            .then(|| self.place(&format!("{file}:{line}")))?
                    });
                // A division by zero, or a null pointer, that was noted before it stopped the process.
                if matches!(what, "FPE" | "SEGV") && out.iter().any(|s: &Seen| s.at == at) {
                    break;
                }
                if what == "stack-overflow" {
                    // The crash itself says enough.
                    break;
                }
                let access = lines.get(i + 1).map_or("", |l| l.trim());
                let access = access.split(" at ").next().unwrap_or("");
                let access = if access.starts_with("READ") || access.starts_with("WRITE") {
                    access
                } else {
                    ""
                };
                out.push(Seen {
                    kind: Kind::Memory,
                    why: if access.is_empty() {
                        what.to_string()
                    } else {
                        format!("{what}, {access}")
                    },
                    at,
                });
                break;
            }
        }
        // An index past an array and the read that follows are one thing.
        if out
            .iter()
            .any(|s| s.kind == Kind::Memory && s.why.starts_with("index "))
        {
            out.retain(|s| s.kind != Kind::Memory || s.why.starts_with("index "));
        }
        out
    }

    /// Where a process that died says it did, and why.
    #[allow(clippy::type_complexity)]
    fn crash(&self, said: &str) -> Option<(Option<(String, usize)>, String)> {
        let lines: Vec<&str> = said.lines().collect();
        for (i, l) in lines.iter().enumerate() {
            // Rust: `thread 'main' panicked at src/a.rs:3:5:`, then the message.
            if let Some((_, at)) = l.split_once(" panicked at ") {
                let at = at.trim_end_matches(':').rsplit_once(':');
                let why = lines.get(i + 1).map_or("a panic", |l| l.trim());
                return Some((at.and_then(|(at, _)| self.place(at)), why.to_string()));
            }
            if let Some(why) = l.strip_prefix("fatal error: ") {
                return Some((None, why.to_string()));
            }
            // C's assert: `harness: a.c:3: f: Assertion `x' failed.`
            if let (true, Some((at, why))) =
                (l.contains("Assertion "), l.split_once(": Assertion "))
            {
                let mut parts = at.split(':').map(str::trim);
                let at = parts
                    .by_ref()
                    .skip(1)
                    .collect::<Vec<_>>()
                    .windows(2)
                    .find_map(|w| self.place(&format!("{}:{}", w[0], w[1])));
                return Some((at, format!("Assertion {why}")));
            }
        }
        // Python: the last `File "a.py", line 3, in f`, and the message at the end.
        if said.contains("Traceback (most recent call last):") {
            let at = lines.iter().rev().find_map(|l| {
                let (file, rest) = l.trim().strip_prefix("File \"")?.split_once("\", line ")?;
                let line = rest.split(',').next()?;
                self.place(&format!("{file}:{line}"))
            });
            let why = lines.iter().rev().find(|l| !l.trim().is_empty())?;
            return Some((at, why.trim().to_string()));
        }
        crate::program::crashed(said).then(|| {
            let error = lines
                .iter()
                .find(|l| l.contains("Error") || l.contains("panic:"));
            (None, error.unwrap_or(&"a crash").trim().to_string())
        })
    }

    fn line(&self, at: &(String, usize)) -> Option<String> {
        let path = Path::new(&at.0);
        let src = std::fs::read_to_string(path)
            // The copy of a crate names files as the crate does.
            .or_else(|e| match &self.path {
                Some(p) if p.ends_with(&format!("/{}", at.0)) => std::fs::read_to_string(p),
                _ => Err(e),
            })
            .ok()?;
        let line = src.lines().nth(at.1.checked_sub(1)?)?.trim();
        (!line.is_empty()).then(|| line.to_string())
    }

    /// Whether the line that failed is there to fail.
    fn on_purpose(&self, at: &(String, usize)) -> bool {
        let Some(line) = self.line(at) else {
            return false;
        };
        let words: &[&str] = match self.project.manifest.original.lang.as_str() {
            "python" => &["raise", "assert"],
            "typescript" | "javascript" => &["throw"],
            "go" => &["panic("],
            "rust" => &["panic!", "assert!", "assert_eq!", "assert_ne!"],
            "c" => &["assert(", "abort("],
            _ => &[],
        };
        words.iter().any(|w| {
            line.match_indices(w).any(|(i, _)| {
                !line[..i].ends_with(|c: char| c == '_' || c.is_alphanumeric())
                    && !line[i + w.len()..].starts_with(|c: char| {
                        w.ends_with(|c: char| c.is_alphanumeric())
                            && (c == '_' || c.is_alphanumeric())
                    })
            })
        })
    }

    fn problem(&self, args: &[Value], outcome: &Outcome, s: &Seen) -> Problem {
        Problem {
            kind: s.kind,
            call: format!("{}({})", self.sig.name, check::render_args(&self.sig, args)),
            does: outcome.describe(&self.sig),
            why: s.why.clone(),
            file: s
                .at
                .as_ref()
                .map(|(f, _)| f.rsplit('/').next().unwrap_or(f).to_string()),
            line: s.at.as_ref().map(|(_, l)| *l),
            code: s.at.as_ref().and_then(|at| self.line(at)),
            inputs: 1,
            port_takes_it: None,
            answered: matches!(outcome, Outcome::Ok(_)),
            args: args.to_vec(),
        }
    }

    /// Finds a smaller input for each problem, one step for all of them at a time.
    /// Inputs in `hung` get no answer, so they aren't tried again.
    fn shrink(
        &self,
        groups: &mut BTreeMap<(Kind, String), (Problem, Seen)>,
        mut hung: HashSet<String>,
    ) -> Result<()> {
        // Waiting for no answer again and again takes too long, and what isn't steady can't be followed.
        let mut open: Vec<(Kind, String)> = groups
            .keys()
            .filter(|(k, _)| !matches!(k, Kind::Hangs | Kind::Unsteady))
            .cloned()
            .collect();
        let start = Instant::now();
        while !open.is_empty() && start.elapsed() < SHRINK {
            let mut tries: Vec<Vec<Value>> = Vec::new();
            let mut whose = Vec::new();
            for (g, key) in open.iter().enumerate() {
                let args = &groups[key].0.args;
                for (i, p) in self.sig.params.iter().enumerate() {
                    for x in inputs::smaller(&p.ty, &args[i]) {
                        let mut less = args.clone();
                        less[i] = x;
                        if !hung.contains(&Value::Array(less.clone()).to_string()) {
                            tries.push(less);
                            whose.push(g);
                        }
                    }
                }
            }
            if tries.is_empty() {
                break;
            }
            let seen = self.observe(&tries, SMALLER)?;
            let mut better: HashMap<usize, (Problem, Seen)> = HashMap::new();
            for ((args, g), observed) in tries.iter().zip(&whose).zip(&seen) {
                let Some((outcome, seen)) = observed else {
                    continue;
                };
                if matches!(outcome, Outcome::Timeout(_)) {
                    hung.insert(Value::Array(args.clone()).to_string());
                }
                if better.contains_key(g) {
                    continue;
                }
                if let Some(s) = seen.iter().find(|s| s.key() == open[*g]) {
                    better.insert(*g, (self.problem(args, outcome, s), s.clone()));
                }
            }
            let mut next = Vec::new();
            for (g, key) in open.into_iter().enumerate() {
                if let (Some((mut p, s)), Some(slot)) = (better.remove(&g), groups.get_mut(&key)) {
                    p.inputs = slot.0.inputs;
                    *slot = (p, s);
                    next.push(key);
                }
            }
            open = next;
        }
        Ok(())
    }
}

/// Whether the port's contract takes each problem's input. Without a `requires` it does,
/// and with one only Rattle can tell.
fn ask(project: &Project, problems: &mut [Problem]) {
    let level = project.manifest.level;
    if problems.is_empty() || level < crate::project::Level::PanicFree {
        return;
    }
    let narrowed = project
        .port_root()
        .and_then(|root| Ok(std::fs::read_to_string(root)?))
        .and_then(|src| source::find_unit(&src, &project.manifest.unit))
        .map(|f| f.clauses.iter().any(|c| c.keyword == "requires"));
    let answers = match narrowed {
        Ok(false) => Some(vec![true; problems.len()]),
        Ok(true) if runners::rattle_available(project) => {
            let recs: Vec<CaseRec> = problems
                .iter()
                .enumerate()
                .map(|(i, p)| CaseRec {
                    id: i as u64 + 1,
                    args: p.args.clone(),
                    expect: Outcome::Ok(Value::Null),
                    source: "bugs".into(),
                })
                .collect();
            domain::allowed(project, project.sel, &recs).unwrap_or(None)
        }
        _ => None,
    };
    for (p, a) in problems.iter_mut().zip(answers.into_iter().flatten()) {
        p.port_takes_it = Some(a);
    }
}

fn short(s: &str) -> String {
    const MOST: usize = 160;
    if s.chars().count() <= MOST {
        return s.to_string();
    }
    s.chars().take(MOST).chain("...".chars()).collect()
}

/// The input and what the original does with it, in one line.
fn what(p: &Problem) -> String {
    let call = short(&p.call);
    match p.kind {
        Kind::Crashes | Kind::Refuses => format!("`{call}` stops with: {}", short(&p.why)),
        Kind::Hangs | Kind::Misfit => format!("`{call}`: {}", short(&p.why)),
        _ if !p.answered => format!("`{call}`: {}", short(&p.does)),
        _ => format!("`{call}` = `{}`", short(&p.does)),
    }
}

/// What the contract says of the input, where that is known.
fn promise(p: &Problem) -> &'static str {
    match p.port_takes_it {
        Some(true) => " The port's contract takes that input.",
        Some(false) => " The port's `requires` leaves that input out, as far as Rattle can tell.",
        None => "",
    }
}

/// The problems, each in a part of its own.
fn list(problems: &[Problem]) -> String {
    let mut text = String::new();
    let (meant, wrong): (Vec<_>, Vec<_>) = problems.iter().partition(|p| p.kind.meant());
    for (i, p) in wrong.into_iter().enumerate() {
        let _ = writeln!(text, "\n## {}. {}\n", i + 1, p.kind.title());
        let _ = writeln!(text, "- {}", what(p));
        if let (Some(f), Some(l)) = (&p.file, p.line) {
            let code = p.code.as_deref().unwrap_or("");
            let _ = writeln!(text, "- {f}:{l}: `{}`", short(code));
        }
        if p.kind.silent() {
            let _ = writeln!(text, "- {}", short(&p.why));
        }
        let _ = writeln!(
            text,
            "- {} of the inputs tried {} this.{}",
            p.inputs,
            if p.inputs == 1 { "does" } else { "do" },
            promise(p)
        );
    }
    if !meant.is_empty() {
        text.push_str("\n## Probably meant\n\n");
        for p in meant {
            let _ = writeln!(text, "{}", line(p));
        }
    }
    text
}

fn line(p: &Problem) -> String {
    let place = match (&p.file, p.line) {
        (Some(f), Some(l)) => format!(" ({f}:{l})"),
        _ => String::new(),
    };
    let why = if p.kind == Kind::MayWrap {
        format!(": {}", short(&p.why))
    } else {
        String::new()
    };
    format!(
        "- {}: {}{why}{place}.{}",
        p.kind.title(),
        what(p),
        promise(p)
    )
}

/// What goes wrong on the recorded inputs, for the page that a user reads before they lock the contract.
pub fn on_recording(project: &Project) -> Result<Found> {
    let recs = check::load_cases(project)?;
    find(project, recs.into_iter().map(|r| r.args).collect())
}

/// The same as [`list`], a line for each.
pub fn brief(found: &Found) -> String {
    // A number cut off is a detail for whoever writes the port.
    let problems: Vec<&Problem> = found
        .problems
        .iter()
        .filter(|p| p.kind != Kind::MayWrap)
        .collect();
    if problems.is_empty() {
        return "Nothing was seen to go wrong on the recorded inputs. `rattle-anything bugs` tries others.\n"
            .into();
    }
    let mut text = String::new();
    for p in &problems {
        let _ = writeln!(text, "{}", line(p));
    }
    if problems.iter().any(|p| copied(p)) {
        text.push_str(
            "\n**Where it answers, the port copies that answer.** `rattle-anything bugs` says what else you can do.\n",
        );
    }
    text
}

/// Whether a port copies this unless somebody decides otherwise.
fn copied(p: &Problem) -> bool {
    p.kind.silent() && p.answered
}

/// What the user can choose from.
fn decide(problems: &[Problem], lang: &str) -> String {
    let mut text =
        String::from("\n## What should the port do there?\n\nThat is yours to decide.\n\n");
    if problems.iter().any(copied) {
        text.push_str(
            "Where the original answers, the recording takes its answer for the truth, wrong or not, so the gate \
             holds the port to it:\n\n\
             - **Fix the original**, and record again. Then the port copies what is right.\n\
             - **Keep it** if it is meant. The port then has to say so, as with `wrapping_add`.\n\
             - **Leave the input out** of the contract with a `requires`. Callers then have to prove that they never pass it.\n",
        );
        if lang == "c"
            && problems
                .iter()
                .any(|p| matches!(p.kind, Kind::Memory | Kind::Undefined | Kind::Wraps))
        {
            text.push_str(
                "\nIn C, what is undefined can change with the compiler and its flags. Don't keep it.\n",
            );
        }
        text.push('\n');
    }
    if problems.iter().any(|p| !copied(p)) {
        text.push_str(
            "Where the original gives no answer that fits, a port that can't panic can't copy it:\n\n\
             - **Return an `Option` or a `Result`** that says so.\n\
             - **Leave the input out** with a `requires`. You accept how many when you lock the contract.\n\
             - **Fix the original**, and record again.\n",
        );
    }
    text
}
