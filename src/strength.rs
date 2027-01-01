//! Whether a contract allows only one answer, or leaves room for others.
//!
//! "A contract can be too weak and still prove." This looks for that before a wrong program does. The
//! contract becomes a question, a function that takes an argument list and an answer and `requires`
//! what the contract says of them, so a call to it proves only if the contract accepts that answer.
//! Then Rattle is asked about recorded inputs with answers that the original doesn't give. One that
//! proves is an example of the room, not an opinion. Only a build that succeeds counts.
//!
//! Room can be right: a search may return any of several equal places. So the gate says it and
//! doesn't fail, and the person who locks the contract decides.

use crate::check::{self, CaseRec};
use crate::domain::{literal, named};
use crate::gate;
use crate::inputs::{Rng, near};
use crate::project::{Project, STATE_DIR};
use crate::runner::{self, Case, Outcome};
use crate::runners;
use crate::sig::{Signature, Ty};
use crate::source::{self, FnItem};
use crate::strip;
use crate::wire;
use anyhow::{Context, Result, bail};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write;
use std::path::{Path, PathBuf};

const PACKAGE: &str = "strength";
/// Recorded inputs asked about for each unit, and wrong answers for each input.
const INPUTS: usize = 12;
const WRONG: usize = 6;
/// Inputs of each kind that `probes` makes from those.
const PROBES: usize = 5;
/// Each round drops the calls that failed. A compile error can hide failed proofs, so it may take a few.
const ROUNDS: usize = 6;

/// An answer that the original doesn't give, and that Rattle proved the contract accepts.
#[derive(Clone, Debug, Serialize)]
pub struct Room {
    pub call: String,
    pub original: String,
    pub also: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "snake_case", tag = "verdict")]
pub enum Strength {
    /// Two answers that meet it are the same one: a clause says what the answer is, or Rattle proved it.
    OneAnswer {
        by: &'static str,
    },
    LeavesRoom {
        examples: Vec<Room>,
        tried: usize,
    },
    /// Rattle proved neither. `tried` wrong answers were refused, on `inputs` whose right answer it accepts.
    NoneFound {
        tried: usize,
        inputs: usize,
    },
    Unknown {
        why: String,
    },
}

impl Strength {
    pub fn line(&self) -> String {
        match self {
            Strength::OneAnswer { by } => format!("allows only one answer ({by})"),
            Strength::LeavesRoom { examples, .. } => {
                let mut s = "LEAVES ROOM: Rattle proved that it also accepts".to_string();
                for e in examples.iter().take(3) {
                    let _ = write!(
                        s,
                        "\n  {} = {}, where the original says {}",
                        e.call, e.also, e.original
                    );
                }
                if examples.len() > 3 {
                    let _ = write!(s, "\n  and {} more", examples.len() - 3);
                }
                s
            }
            Strength::NoneFound { tried, inputs } => format!(
                "no room found: none of {tried} wrong answers to {inputs} inputs got past it. Rattle didn't prove that there is only one"
            ),
            Strength::Unknown { why } => format!("not known: {why}"),
        }
    }

    /// Whether a person should look: it leaves room, or nothing could be told.
    pub fn wants_a_look(&self) -> bool {
        matches!(self, Strength::LeavesRoom { .. } | Strength::Unknown { .. })
    }
}

/// Whether the clauses say outright what a call gives back: the function is `#[total]`, and an `ensures`
/// says `result ≡ ..`, and one says `x.new ≡ ..` for each `&mut` parameter, of something that names
/// neither. An implication or an alternative says less, so it doesn't count.
pub fn result_fixed(src: &str, unit: &str, sig: &Signature) -> bool {
    let Ok(f) = source::find_unit(src, unit) else {
        return false;
    };
    let fixes = |what: &str| {
        f.clauses.iter().any(|c| {
            c.keyword == "ensures"
                && c.body
                    .trim()
                    .strip_prefix(what)
                    .and_then(|r| r.trim_start().strip_prefix('≡'))
                    .is_some_and(|rest| {
                        source::find_word(rest, "result", 0).is_none()
                            && !rest.contains(".new")
                            && !rest.contains(['→', '⊎', '↔', '⇒'])
                    })
        })
    };
    f.has_attr("total")
        && (sig.ret == Ty::Unit || fixes("result"))
        && sig
            .mutables()
            .iter()
            .all(|p| fixes(&format!("{}.new", p.name)))
}

/// Renames a word, which may hold a dot (`v.old`), in a clause. AnTT names may have `-`, `?` and `'` in them.
fn rename(text: &str, from: &str, to: &str) -> String {
    let part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '?' | '\'');
    let mut out = String::new();
    let mut rest = text;
    let mut before = None;
    while let Some(at) = rest.find(from) {
        let prev = rest[..at].chars().next_back().or(before);
        let next = rest[at + from.len()..].chars().next();
        out.push_str(&rest[..at]);
        let whole = !prev.is_some_and(|c| part(c) || c == '.') && !next.is_some_and(part);
        out.push_str(if whole { to } else { from });
        before = from.chars().next_back();
        rest = &rest[at + from.len()..];
    }
    out.push_str(rest);
    out
}

/// What a call gives back, as parameters of the question: the word a clause uses, the type, and the type
/// as the port writes it, which may name a type parameter.
fn answers(sig: &Signature) -> Vec<(String, Ty, String)> {
    let mut out = Vec::new();
    if sig.ret != Ty::Unit {
        let text = sig.port_ret().rust("");
        out.push(("result".to_string(), sig.ret.clone(), text));
    }
    for (p, q) in sig.params.iter().zip(sig.port_params()) {
        if p.mutable {
            out.push((format!("{}.new", p.name), p.ty.owned(), owned_text(&q.ty)));
        }
    }
    out
}

/// The owned form of a type, with its type parameters kept.
fn owned_text(ty: &Ty) -> String {
    match ty {
        Ty::List { elem, .. } => format!("Vec<{}>", elem.rust("")),
        Ty::Str { .. } => "String".into(),
        t => t.rust(""),
    }
}

/// The question about one unit: `accepts_N(arguments, answer)`, and `one_N`, which holds if two answers
/// that the contract accepts are always the same.
struct Question {
    unit: usize,
    sig: Signature,
    code: String,
}

impl Question {
    /// `header` is the function's, up to its clauses.
    fn new(unit: usize, sig: Signature, f: &FnItem, header: &str) -> Result<Question> {
        if let Some(c) = f
            .clauses
            .iter()
            .find(|c| c.keyword != "requires" && c.keyword != "ensures")
        {
            bail!("a `{}` clause can't be asked about", c.keyword);
        }
        let outs = answers(&sig);
        if outs.is_empty() {
            bail!("it gives nothing back");
        }
        let used: HashSet<String> = f
            .clauses
            .iter()
            .flat_map(|c| source::words(&c.body))
            .chain(sig.params.iter().map(|p| p.name.clone()))
            .collect();
        let fresh = |base: &str| {
            let mut name = base.to_string();
            while used.contains(&name) {
                name.push('_');
            }
            name
        };
        let params: Vec<String> = sig
            .port_params()
            .iter()
            .map(|p| {
                if p.mutable {
                    format!(
                        "{}: {}",
                        fresh(&format!("{}_old", p.name)),
                        owned_text(&p.ty)
                    )
                } else {
                    format!("{}: {}", p.name, p.ty.rust(""))
                }
            })
            .collect();
        let named = |base: &str| -> Vec<(String, String, String)> {
            outs.iter()
                .enumerate()
                .map(|(i, (word, _, ty))| (word.clone(), fresh(&format!("{base}{i}")), ty.clone()))
                .collect()
        };
        // Clauses of the contract, about an answer by these names.
        let about = |names: &[(String, String, String)], keyword: &str| {
            let mut s = String::new();
            for c in f.clauses.iter().filter(|c| c.keyword == keyword) {
                let mut body = source::collapse(&without_comments(&c.body));
                for p in sig.mutables() {
                    body = rename(
                        &body,
                        &format!("{}.old", p.name),
                        &fresh(&format!("{}_old", p.name)),
                    );
                }
                for (word, name, _) in names {
                    body = rename(&body, word, name);
                }
                let _ = writeln!(s, "    requires {{ {body} }}");
            }
            s
        };
        let list = |names: &[(String, String, String)]| -> Vec<String> {
            names.iter().map(|(_, n, t)| format!("{n}: {t}")).collect()
        };
        let (a, b) = (named("answer"), named("other"));
        let same: Vec<String> = a
            .iter()
            .zip(&b)
            .map(|((_, x, _), (_, y, _))| format!("    ensures {{ {x} ≡ {y} }}\n"))
            .collect();
        let one = [params.clone(), list(&a)].concat().join(", ");
        let two = [params, list(&a), list(&b)].concat().join(", ");
        let given = about(&[], "requires");
        // A clause about real numbers needs the contract's universe level.
        let (levels, bounds) = strip::levels(header);
        let mut vars: Vec<String> = levels.iter().map(|l| format!("level {l}")).collect();
        let angle = droppable(&sig);
        vars.extend(
            angle
                .strip_prefix('<')
                .and_then(|a| a.strip_suffix('>'))
                .map(str::to_string),
        );
        let angle = if vars.is_empty() {
            String::new()
        } else {
            format!("<{}>", vars.join(", "))
        };
        let given = if bounds.is_empty() {
            given
        } else {
            format!("    where {}\n{given}", bounds.join(", "))
        };
        let code = format!(
            "#[total]\npub fn accepts_{unit}{angle}({one})\n{given}{}{{\n}}\n\n\
             #[total]\npub fn one_{unit}{angle}({two})\n{given}{}{}{}{{\n}}\n",
            about(&a, "ensures"),
            about(&a, "ensures"),
            about(&b, "ensures"),
            same.join("")
        );
        Ok(Question { unit, sig, code })
    }

    /// A call that proves only if the contract accepts `answer` to `args`.
    fn call(&self, name: &str, args: &[Value], answer: &Value) -> Result<String> {
        let mut out = Vec::new();
        for (p, v) in self.sig.params.iter().zip(args) {
            let ty = if p.mutable {
                p.ty.owned()
            } else {
                p.ty.clone()
            };
            out.push(literal(&ty, v, "")?);
        }
        let outs = answers(&self.sig);
        if self.sig.mutables().is_empty() {
            out.push(literal(&self.sig.ret, answer, "")?);
        } else {
            // The return value, then each `&mut` parameter's last value.
            let parts = answer.as_array().context("an answer with its parameters")?;
            let skip = usize::from(self.sig.ret == Ty::Unit);
            for ((_, ty, _), v) in outs.iter().zip(&parts[skip..]) {
                out.push(literal(ty, v, "")?);
            }
        }
        Ok(format!(
            "pub fn {name}() {{ accepts_{}{}({}); }}",
            self.unit,
            self.sig.turbofish(""),
            out.join(", ")
        ))
    }
}

/// The signature's type parameters, each with `Drop`: a question lets go of all that it is given.
fn droppable(sig: &Signature) -> String {
    let mut sig = sig.clone();
    if let Some(g) = &mut sig.generic {
        for v in &mut g.vars {
            if !v.bounds.iter().any(|b| b == "Drop" || b == "Copy") {
                v.bounds.push("Drop".into());
            }
        }
    }
    sig.angle()
}

fn without_comments(body: &str) -> String {
    body.lines()
        .map(|l| l.split("//").next().unwrap_or(l))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Recorded cases to ask about: small ones, with answers that differ, and some at random.
pub fn pick(sig: &Signature, recs: &[CaseRec], count: usize) -> Vec<CaseRec> {
    let ty = sig.out_ty();
    let size = |r: &CaseRec| {
        check::render_args(sig, &r.args).len()
            + match &r.expect {
                Outcome::Ok(v) => wire::render(&ty, v).len(),
                _ => 0,
            }
    };
    let mut ok: Vec<&CaseRec> = recs
        .iter()
        .filter(|r| matches!(r.expect, Outcome::Ok(_)) && size(r) < 300)
        .collect();
    ok.sort_by_key(|r| (size(r), r.id));
    let mut taken: Vec<CaseRec> = Vec::new();
    let mut seen = HashSet::new();
    for r in &ok {
        let Outcome::Ok(v) = &r.expect else { continue };
        if taken.len() < count.div_ceil(2) && seen.insert(wire::render(&ty, v)) {
            taken.push((*r).clone());
        }
    }
    let mut rng = Rng::new(11);
    ok.retain(|r| !taken.iter().any(|t| t.id == r.id));
    while taken.len() < count && !ok.is_empty() {
        taken.push(ok.remove(rng.below(ok.len() as u64) as usize).clone());
    }
    taken
}

/// A way to make another list from one.
type Change = dyn Fn(&[Value]) -> Vec<Value>;

/// `picked`, then inputs made from them that are more likely to have several good answers: where another
/// parameter is an item of a list, as what a search looks for, and with each item twice, and backwards.
/// The original answers these now.
fn probes(project: &Project, sig: &Signature, picked: Vec<CaseRec>) -> Result<Vec<CaseRec>> {
    let mut seen: HashSet<String> = picked
        .iter()
        .map(|r| check::render_args(sig, &r.args))
        .collect();
    let mut more: Vec<Vec<Value>> = Vec::new();
    let twice = |l: &[Value]| l.iter().flat_map(|x| [x.clone(), x.clone()]).collect();
    let backwards = |l: &[Value]| l.iter().rev().cloned().collect();
    let kinds: [&Change; 3] = [&|l| l.to_vec(), &twice, &backwards];
    for change in kinds {
        let from = more.len();
        for r in &picked {
            for (i, p) in sig.params.iter().enumerate() {
                let (Ty::List { elem, .. }, Value::Array(items)) = (&p.ty, &r.args[i]) else {
                    continue;
                };
                if items.is_empty() || items.len() > 8 {
                    continue;
                }
                let mut args = r.args.clone();
                args[i] = Value::Array(change(items));
                for (j, q) in sig.params.iter().enumerate() {
                    if j != i && q.ty.owned() == elem.owned() {
                        args[j] = items[items.len() / 2].clone();
                    }
                }
                if more.len() - from < PROBES && seen.insert(check::render_args(sig, &args)) {
                    more.push(args);
                }
            }
        }
    }
    let mut out = picked;
    if more.is_empty() {
        return Ok(out);
    }
    let cases: Vec<Case> = more
        .iter()
        .enumerate()
        .map(|(i, args)| Case { id: i as u64, args })
        .collect();
    let answers = runner::run(&runners::original(project)?, sig, &cases)?;
    for (i, args) in more.iter().enumerate() {
        if let Some(expect @ Outcome::Ok(_)) = answers.get(&(i as u64)) {
            out.push(CaseRec {
                id: u64::MAX - i as u64,
                args: args.clone(),
                expect: expect.clone(),
                source: "asked".into(),
            });
        }
    }
    Ok(out)
}

struct Ask {
    unit: usize,
    /// The recorded case, and whether this is the original's own answer to it.
    case: u64,
    right: bool,
    room: Room,
    code: String,
}

/// The strength of each unit's contract, by index. Without Rattle, those that no clause settles are unknown.
pub fn check(project: &Project, units: &[usize]) -> Result<BTreeMap<usize, Strength>> {
    let src = std::fs::read_to_string(project.port_root()?)?;
    let mut out = BTreeMap::new();
    let mut questions = Vec::new();
    let mut asks: BTreeMap<String, Ask> = BTreeMap::new();
    for &unit in units {
        let view = project.view(unit);
        let sig = view.sig()?;
        let f = source::find_unit(&src, &view.manifest.unit)?;
        if let Some(files) = sig.files()
            && !result_fixed(&src, &files.name, &files)
        {
            let why = format!("no clause says outright which files `{}` gives", files.name);
            out.insert(unit, Strength::Unknown { why });
            continue;
        }
        if result_fixed(&src, &view.manifest.unit, &sig) {
            out.insert(
                unit,
                Strength::OneAnswer {
                    by: "a clause says what it is",
                },
            );
            continue;
        }
        if !f.clauses.iter().any(|c| c.keyword == "ensures") {
            let why = "it says nothing about the answer".into();
            out.insert(unit, Strength::Unknown { why });
            continue;
        }
        if !runners::rattle_available(project) {
            let why = "only Rattle can tell, and it isn't installed here".into();
            out.insert(unit, Strength::Unknown { why });
            continue;
        }
        let q = match Question::new(unit, sig, &f, &src[f.fn_start..f.header_end]) {
            Ok(q) => q,
            Err(e) => {
                out.insert(
                    unit,
                    Strength::Unknown {
                        why: format!("{e:#}"),
                    },
                );
                continue;
            }
        };
        let ty = q.sig.out_ty();
        let recs = check::load_cases(&view)?;
        let mut n = 0;
        for r in probes(&view, &q.sig, pick(&q.sig, &recs, INPUTS))? {
            let Outcome::Ok(right) = &r.expect else {
                continue;
            };
            let wrong = near(&ty, right).into_iter().take(WRONG);
            for (k, v) in std::iter::once(right.clone()).chain(wrong).enumerate() {
                let name = format!("case_{unit}_{n}");
                n += 1;
                let Ok(code) = q.call(&name, &r.args, &v) else {
                    continue;
                };
                let room = Room {
                    call: format!("{}({})", q.sig.name, check::render_args(&q.sig, &r.args)),
                    original: wire::render(&ty, right),
                    also: wire::render(&ty, &v),
                };
                asks.insert(
                    name,
                    Ask {
                        unit,
                        case: r.id,
                        right: k == 0,
                        room,
                        code,
                    },
                );
            }
        }
        questions.push(q);
    }
    if questions.is_empty() {
        return Ok(out);
    }

    let mut open: HashSet<String> = asks.keys().cloned().collect();
    open.extend(questions.iter().map(|q| format!("one_{}", q.unit)));
    let mut why = Some("too many rounds of failures".to_string());
    write(project, &questions, &asks, &open)?;
    let memory = memory(project);
    let mut failures = memory.as_deref().map(recall).unwrap_or_default();
    open.retain(|n| !failures.contains(n));
    for _ in 0..ROUNDS {
        write(project, &questions, &asks, &open)?;
        let label = format!("//{STATE_DIR}/{PACKAGE}:port");
        let (ok, log) = runners::bazel_build(&project.dir, &label)?;
        if ok {
            why = None;
            break;
        };
        let failed = named(&log);
        let before = open.len();
        failures.extend(open.iter().filter(|n| failed.contains(*n)).cloned());
        open.retain(|n| !failed.contains(n));
        if open.len() == before {
            why = Some(broken(&log));
            break;
        }
    }
    if let (None, Some(file)) = (&why, &memory) {
        remember(file, &failures);
    }
    for q in &questions {
        let strength = if let Some(why) = &why {
            Strength::Unknown { why: why.clone() }
        } else if open.contains(&format!("one_{}", q.unit)) {
            Strength::OneAnswer {
                by: "Rattle proved it",
            }
        } else {
            verdict(q.unit, &asks, &open)
        };
        out.insert(q.unit, strength);
    }
    Ok(out)
}

/// Where the calls that fail are kept between runs, since Bazel keeps only what succeeds: a file of this machine's
/// cache, not of the project, named after all that `write` has just written for the first round and the compiler.
/// It only saves asking again. What a verdict rests on is built each time.
fn memory(project: &Project) -> Option<PathBuf> {
    let compiler = runners::compiler_path(project)?;
    let about = std::fs::metadata(&compiler).ok()?;
    let mut all = format!(
        "{}\n{}\n{:?}\n",
        compiler.display(),
        about.len(),
        about.modified().ok()?
    );
    let dir = project.state().join(PACKAGE);
    let mut files = crate::lint::files_under(&dir);
    files.sort();
    for file in files {
        let text = std::fs::read_to_string(&file).ok()?;
        let name = file.strip_prefix(&dir).ok()?.display();
        let _ = writeln!(all, "{name} {}\n{text}", text.len());
    }
    let name = format!("{}.json", gate::hash(&all));
    Some(runners::cache_dir()?.join(PACKAGE).join(name))
}

fn recall(file: &Path) -> BTreeSet<String> {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Not being able to write it costs time and nothing else.
fn remember(file: &Path, failures: &BTreeSet<String>) {
    if let (Some(dir), Ok(text)) = (file.parent(), serde_json::to_string(failures)) {
        let _ = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(file, text));
    }
}

/// Why a build that names no call failed, in a line: this goes on a page for a person.
fn broken(log: &str) -> String {
    if log.contains("The repository's path is") {
        return "MODULE.bazel names a folder for Rattle that isn't on this machine. `rattle-anything bridge \
                --refresh DIR` sets it"
            .into();
    }
    let line = log
        .lines()
        .find(|l| l.starts_with("error") || l.starts_with("ERROR"))
        .unwrap_or("Bazel gave no reason");
    let line: String = line.chars().take(200).collect();
    format!("the question to Rattle doesn't build ({line})")
}

/// What the calls that proved, `open`, say of one unit.
fn verdict(unit: usize, asks: &BTreeMap<String, Ask>, open: &HashSet<String>) -> Strength {
    let mine: Vec<(&String, &Ask)> = asks.iter().filter(|(_, a)| a.unit == unit).collect();
    let mut examples: Vec<Room> = mine
        .iter()
        .filter(|(n, a)| !a.right && open.contains(*n))
        .map(|(_, a)| a.room.clone())
        .collect();
    examples.sort_by_key(|e| (e.call.len() + e.also.len(), e.call.clone()));
    // One for each input, then second ones.
    let mut had: BTreeMap<String, usize> = BTreeMap::new();
    let turns: Vec<usize> = examples
        .iter()
        .map(|e| {
            let n = had.entry(e.call.clone()).or_default();
            *n += 1;
            *n
        })
        .collect();
    let mut order: Vec<(usize, Room)> = turns.into_iter().zip(examples).collect();
    order.sort_by_key(|(turn, _)| *turn);
    let examples: Vec<Room> = order.into_iter().map(|(_, e)| e).collect();
    // A refusal says something only where Rattle could show that the right answer is accepted.
    let sure: HashSet<u64> = mine
        .iter()
        .filter(|(n, a)| a.right && open.contains(*n))
        .map(|(_, a)| a.case)
        .collect();
    let tried = mine
        .iter()
        .filter(|(_, a)| !a.right && sure.contains(&a.case))
        .count();
    if !examples.is_empty() {
        Strength::LeavesRoom { examples, tried }
    } else if tried == 0 {
        let why =
            "Rattle's default tactic can't tell. It didn't prove that the contract accepts even the original's own answers, so it says nothing of others"
                .into();
        Strength::Unknown { why }
    } else {
        Strength::NoneFound {
            tried,
            inputs: sure.len(),
        }
    }
}

/// Writes a package with the questions and the calls in `open`.
fn write(
    project: &Project,
    questions: &[Question],
    asks: &BTreeMap<String, Ask>,
    open: &HashSet<String>,
) -> Result<()> {
    let dir = project.state().join(PACKAGE);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).with_context(|| format!("clearing {}", dir.display()))?;
    }
    for sub in ["src", "proofs"] {
        std::fs::create_dir_all(dir.join(sub))?;
    }
    for sub in ["specs", "lemmas"] {
        for from in crate::lint::files_under(&project.dir.join(sub)) {
            let to = dir.join(from.strip_prefix(&project.dir)?);
            std::fs::create_dir_all(to.parent().context("a file's folder")?)?;
            std::fs::copy(&from, &to).with_context(|| format!("copying {}", from.display()))?;
        }
    }
    // The crate has the port's name, since its specs may import each other by it.
    std::fs::write(
        dir.join("BUILD.bazel"),
        "# Generated by `rattle-anything`: the port's contract as a question, to see which answers it accepts.\n\
         load(\"@rattle//bazel:rules.bzl\", \"rattle_library\")\n\n\
         rattle_library(\n    name = \"port\",\n    deps = [\"@rattle//library/std\"],\n)\n",
    )?;
    std::fs::write(
        dir.join("proofs/Lib.antt"),
        "pub from Rattle.core.specs.Lemmas.Auto use auto as default_tactic\n",
    )?;
    let mut code = String::new();
    for q in questions {
        // `one_N` is dropped once it fails, and `accepts_N` stays for the calls.
        let end = q.code.find(&format!("\n#[total]\npub fn one_{}", q.unit));
        let keep = open.contains(&format!("one_{}", q.unit));
        code.push_str(match end {
            Some(end) if !keep => &q.code[..end],
            _ => &q.code,
        });
        code.push('\n');
    }
    for (name, a) in asks {
        if open.contains(name) {
            code.push_str(&a.code);
            code.push('\n');
        }
    }
    let mut src =
        String::from("//! Generated by `rattle-anything`.\n#![targets(\"x86_64-linux\")]\n\n");
    let mut specs = String::new();
    for sub in ["specs", "lemmas"] {
        for file in crate::lint::files_under(&dir.join(sub)) {
            specs.push_str(&std::fs::read_to_string(file)?);
        }
    }
    let types: String = questions.iter().map(|q| q.code.as_str()).collect();
    for (_, items) in gate::contract_items(project, &[&types, &specs])? {
        for item in items {
            // Every item is in this one file, so what the port's modules take from each other is here.
            if !item.contains("use crate::") && !item.contains("use super::") {
                src.push_str(&item);
                src.push('\n');
            }
        }
    }
    src.push_str(&code);
    std::fs::write(dir.join("src/lib.rt"), src)?;
    Ok(())
}

/// The gate's step: a line for each unit, and whether a person should look.
pub fn step(project: &Project) -> Result<(bool, String)> {
    let units = project.all_units();
    let all: Vec<usize> = (0..units.len()).collect();
    let mut look = false;
    let mut lines = Vec::new();
    for (i, s) in check(project, &all)? {
        look |= s.wants_a_look();
        lines.push(if units.len() > 1 {
            format!("`{}`: {}", units[i].unit, s.line())
        } else {
            s.line()
        });
    }
    Ok((look, lines.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_contract_that_fixes_the_result() {
        let f = |clauses: &str, sig: &str| {
            let sig = Signature::parse(sig).unwrap();
            let src = format!("#[total]\npub {sig}\n{clauses}\n{{\n    0\n}}\n");
            result_fixed(&src, "f", &sig)
        };
        let plain = "fn f(x: i32) -> bool";
        assert!(f("ensures { result ≡ specs.f x }", plain));
        assert!(f(
            "ensures small { x ≡ x } ensures is { result ≡ specs.f x }",
            plain
        ));
        assert!(!f("ensures { leb_ℤ (pos 0) x → result ≡ true }", plain));
        assert!(
            !f("ensures { result ≡ true → x ≡ pos 0 }", plain),
            "it says what follows from an answer"
        );
        assert!(!f("ensures { result ≡ true ⊎ x ≡ pos 0 }", plain));
        assert!(!f("ensures { result ≡ not result }", plain));
        let changes = "fn f(v: &mut Vec<u8>) -> bool";
        assert!(
            !f("ensures { result ≡ specs.f v.old }", changes),
            "`v` can change unseen"
        );
        assert!(f(
            "ensures { result ≡ specs.f v.old } ensures { v.new ≡ specs.g v.old }",
            changes
        ));
        let src = "#[never_panics]\npub fn f(x: i32) -> bool\n    ensures { result ≡ specs.f x }\n{\n    x > 0\n}\n";
        assert!(
            !result_fixed(src, "f", &Signature::parse(plain).unwrap()),
            "not total"
        );
    }

    #[test]
    fn renames_whole_words() {
        assert_eq!(
            rename("result.0 ≡ x → result-ok ≡ my_result", "result", "a"),
            "a.0 ≡ x → result-ok ≡ my_result"
        );
        assert_eq!(
            rename("(v.old) ≡ v.older + w.v.old", "v.old", "b"),
            "(b) ≡ v.older + w.v.old"
        );
        assert_eq!(
            rename("resultresult result", "result", "a"),
            "resultresult a"
        );
    }

    #[test]
    fn asks_about_an_answer() {
        let src = "#[total]\npub fn f(v: &mut Vec<u8>, answer0: u8) -> bool\n    requires { answer0 < length v.old }\n    // Words.\n    ensures { length v.new ≤ length v.old }\n    ensures { result ≡ true }\n{\n    true\n}\n";
        let sig = Signature::parse("fn f(v: &mut Vec<u8>, answer0: u8) -> bool").unwrap();
        let f = source::find_unit(src, "f").unwrap();
        let q = Question::new(3, sig.clone(), &f, &src[f.fn_start..f.header_end]).unwrap();
        assert!(q.code.starts_with("#[total]\npub fn accepts_3(v_old: Vec<u8>, answer0: u8, answer0_: bool, answer1: Vec<u8>)\n    requires { answer0 < length v_old }\n    requires { length answer1 ≤ length v_old }\n    requires { answer0_ ≡ true }\n{\n}\n"), "{}", q.code);
        assert!(
            q.code
                .contains("    ensures { answer0_ ≡ other0 }\n    ensures { answer1 ≡ other1 }\n"),
            "{}",
            q.code
        );
        assert_eq!(
            q.call("case_3_0", &[json!([1, 2]), json!(0)], &json!([true, [2]]))
                .unwrap(),
            "pub fn case_3_0() { accepts_3(vec![1u8, 2u8], 0u8, true, vec![2u8]); }"
        );
    }

    #[test]
    fn failures_are_remembered_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("strength/ab.json");
        assert!(recall(&file).is_empty());
        let failures: BTreeSet<String> = ["case_0_1".into(), "one_0".into()].into();
        remember(&file, &failures);
        assert_eq!(recall(&file), failures);
        // A file that was cut short only means asking again.
        std::fs::write(&file, "[\"case_0_1\", ").unwrap();
        assert!(recall(&file).is_empty());
    }

    #[test]
    fn a_broken_build_has_a_short_reason() {
        let moved =
            "ERROR: a\nError in fail: The repository's path is \"/x\" but it does not exist\n";
        assert!(broken(moved).contains("bridge --refresh"));
        let full = "INFO: b\nerror: No space left on device (os error 28)\nmore\n";
        assert_eq!(
            broken(full),
            "the question to Rattle doesn't build (error: No space left on device (os error 28))"
        );
    }

    #[test]
    fn a_refusal_counts_only_where_the_right_answer_is_accepted() {
        let ask = |case, right| Ask {
            unit: 0,
            case,
            right,
            room: Room {
                call: format!("f({case})"),
                original: "1".into(),
                also: "2".into(),
            },
            code: String::new(),
        };
        let asks: BTreeMap<String, Ask> = [
            ("a", 1, true),
            ("b", 1, false),
            ("c", 2, true),
            ("d", 2, false),
        ]
        .into_iter()
        .map(|(n, c, r)| (n.to_string(), ask(c, r)))
        .collect();
        let open = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<HashSet<_>>();
        assert!(matches!(
            verdict(0, &asks, &open(&["a"])),
            Strength::NoneFound {
                tried: 1,
                inputs: 1
            }
        ));
        assert!(matches!(
            verdict(0, &asks, &open(&[])),
            Strength::Unknown { .. }
        ));
        let Strength::LeavesRoom { examples, .. } = verdict(0, &asks, &open(&["a", "d"])) else {
            panic!()
        };
        assert_eq!(examples[0].call, "f(2)");
    }
}
