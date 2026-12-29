//! `contract review`: a contract as a person can read it before they lock it.
//!
//! A proof is only as good as its contract, and a contract is in proof notation. So this puts the words
//! that the port's author wrote above each clause next to it, says what each term of the specs means, shows
//! what the original answered to a few inputs, and what else the contract would accept. The words are the
//! author's and nothing checks them. The examples are real runs, and the wrong answers are Rattle's proofs.
//! The page says which is which.

use crate::bugs;
use crate::check::{self, CaseRec, Report};
use crate::gate::{self, LockState};
use crate::lint;
use crate::program;
use crate::project::{Level, Project};
use crate::runner::Outcome;
use crate::sig::Signature;
use crate::source::{self, FnItem};
use crate::strength::{self, Strength};
use crate::wire;
use anyhow::Result;
use serde_json::json;
use std::collections::HashSet;
use std::fmt::Write;

const EXAMPLES: usize = 6;

/// A definition of the specs, and the words above it.
struct Term {
    name: String,
    words: Option<String>,
    /// The words of its definition, to find the terms it uses.
    uses: HashSet<String>,
}

pub fn review(project: &Project, unit: Option<&str>) -> Result<Report> {
    let root = project.port_root()?;
    let src = std::fs::read_to_string(&root)?;
    let views = project.views(unit)?;
    let level = project.manifest.level;
    let terms = terms(project)?;
    let strengths = if level == Level::Correct {
        strength::check(project, &views.iter().map(|v| v.sel).collect::<Vec<_>>())?
    } else {
        Default::default()
    };

    let names: Vec<String> = views
        .iter()
        .map(|v| format!("`{}`", v.manifest.unit))
        .collect();
    let mut text = format!("# What you agree to: {}\n\n", names.join(", "));
    text.push_str(match gate::lock_state(project)? {
        LockState::Missing => "Nobody has locked this contract yet.",
        LockState::Matches => "This contract is locked, and is as it was then.",
        LockState::Changed { .. } => {
            "**This contract changed since it was locked.** `contract check` shows how."
        }
        LockState::Broken(_) => "**The lock isn't valid.** `contract check` says why.",
    });
    let _ = writeln!(text, " It is for level {level}: {}.\n", level.claim());
    text.push_str(
        "The plain words are the port's author's, and nothing checks them against the notation below them. The \
         examples are real runs of the original.\n",
    );

    let dependencies = crate::dependencies::review(project, &mut text)?;
    let untracked = crate::dependencies::untracked(project)?;
    let mut missing = Vec::new();
    let mut units = Vec::new();
    for v in &views {
        let name = &v.manifest.unit;
        let sig = v.sig()?;
        let mut all_used = Vec::new();
        for g in sig.functions() {
            let f = source::find_unit(&src, &g.name)?;
            let _ = writeln!(text, "\n## `{g}`\n");
            if let Some(note) = g.stand_in_note() {
                let _ = writeln!(text, "This one is generic: {note}.\n");
            }
            if let Some(d) = source::words_above(&src, f.fn_start, "///") {
                let _ = writeln!(text, "{d}\n");
            }
            for (keyword, title) in [
                ("ensures", "What it promises"),
                ("requires", "Only if (without this, it promises nothing)"),
                ("", "Other clauses"),
            ] {
                let mut listed = Vec::new();
                for c in &f.clauses {
                    let other = c.keyword != "ensures" && c.keyword != "requires";
                    if c.keyword != keyword && !(keyword.is_empty() && other) {
                        continue;
                    }
                    let notation = source::collapse(&src[c.start..c.end]);
                    let words = source::words_above(&src, c.start, "//");
                    if words.is_none() {
                        missing.push(format!("`{}`: `{notation}`", g.name));
                    }
                    let _ = write!(
                        text,
                        "{}- {}\n  `{notation}`\n",
                        if listed.is_empty() {
                            format!("**{title}**\n\n")
                        } else {
                            String::new()
                        },
                        words.clone().unwrap_or("**No plain words yet.**".into()),
                    );
                    listed.push(json!({"clause": notation, "words": words}));
                }
                if !listed.is_empty() {
                    text.push('\n');
                }
                if keyword == "ensures" && listed.is_empty() {
                    text.push_str(
                    "**It promises nothing about the answer.** Only the tests compare that.\n\n",
                );
                }
            }

            let used = used_terms(&src, &f, &terms);
            if !used.is_empty() {
                text.push_str("**The terms**\n\n");
                for t in &used {
                    let words = t.words.as_deref().unwrap_or("**No plain words yet.**");
                    let _ = writeln!(text, "- `{}`: {}", t.name, words.replace("\n\n", " "));
                    if t.words.is_none() {
                        missing.push(format!("the term `{}` in specs/", t.name));
                    }
                }
                text.push('\n');
            }
            all_used.extend(used);
        }
        all_used.dedup_by_key(|t| t.name.clone());

        let examples = examples(v, &sig, &mut text)?;
        // No recording means no examples either, and that was said.
        let wrong_there = v.cases_path().exists().then(|| bugs::on_recording(v));
        if let Some(found) = &wrong_there {
            text.push_str("**Where the original itself goes wrong**\n\n");
            text.push_str(&match found {
                Ok(f) => bugs::brief(f),
                Err(e) => format!("Not checked: {}.\n", short(&format!("{e:#}"))),
            });
            text.push('\n');
        }
        let strength = strengths.get(&v.sel);
        if let Some(s) = strength {
            text.push_str("**Would it accept a wrong answer?**\n\n");
            text.push_str(&wrong(s));
        }
        units.push(json!({
            "unit": name,
            "terms": all_used.iter().map(|t| json!({"name": t.name, "words": t.words})).collect::<Vec<_>>(),
            "examples": examples,
            "original_goes_wrong": wrong_there.and_then(|f| f.ok()).map(|f| f.problems),
            "strength": strength,
        }));
    }

    missing.dedup();
    text.push_str("\n## Before you lock it\n\n");
    if !untracked.is_empty() {
        let it = if untracked.len() == 1 { "it" } else { "them" };
        let _ = writeln!(
            text,
            "**The lock doesn't cover {} that the original uses or is built with:** {}. A change there could change the original's \
             answers, and the lock would still match. To cover {it}, run `rattle-anything contract track DIR --auto`, \
             or name {it} with `--include FILE`, and then review and lock.\n",
            if untracked.len() == 1 {
                "a file".to_string()
            } else {
                format!("{} files", untracked.len())
            },
            crate::dependencies::named(&untracked),
        );
    }
    if !missing.is_empty() {
        let _ = writeln!(
            text,
            "**{} without plain words.** Whoever wrote the contract writes them, as a comment right above each: \
             `//` in {}, `--` in specs/.\n",
            if missing.len() == 1 {
                "1 part is".to_string()
            } else {
                format!("{} parts are", missing.len())
            },
            root.strip_prefix(&project.dir).unwrap_or(&root).display()
        );
        for m in &missing {
            let _ = writeln!(text, "- {m}");
        }
        text.push('\n');
    }
    text.push_str(
        "- Is each sentence what you meant? Is something you count on missing?\n\
         - Are the examples right? The original may be wrong too, and the port copies it.\n\
         - Is every other answer that it would accept fine with you?\n\n\
         If so, lock it yourself: `rattle-anything contract lock`. `contract show` has the whole notation, \
         with the definitions of the terms.\n",
    );
    Ok(Report {
        text,
        ok: missing.is_empty(),
        json: json!({"units": units, "without_words": missing, "dependencies": dependencies, "untracked": untracked}),
    })
}

/// A few recorded cases, and one where the original gave no answer.
fn examples(v: &Project, sig: &Signature, text: &mut String) -> Result<Vec<serde_json::Value>> {
    let Ok(recs) = check::load_cases(v) else {
        text.push_str("**Examples:** none, since nothing is recorded yet.\n\n");
        return Ok(Vec::new());
    };
    let ty = sig.out_ty();
    let mut out = Vec::new();
    text.push_str("**Examples, from the original**\n\n");
    let recs_told = if sig.reads_files {
        // Those that name the most files say the most. Every argument has a file, as nobody knows here
        // which ones the program takes for names.
        let named = |r: &CaseRec| program::names_files(&r.args).min(3);
        let most = recs.iter().map(named).max().unwrap_or(0);
        let told: Vec<_> = recs.iter().filter(|r| named(r) == most).cloned().collect();
        strength::pick(sig, &told, EXAMPLES)
    } else {
        strength::pick(sig, &recs, EXAMPLES)
    };
    for r in recs_told {
        if let Outcome::Ok(answer) = &r.expect {
            if v.is_program() {
                let (call, answer) = program::told(&sig.name, &r.args, Some(answer));
                let (call, answer) = (call.replace("\\'", "'"), answer.replace("\\'", "'"));
                let _ = writeln!(text, "- `{call}`: `{answer}`");
                out.push(json!({"call": call.replace('`', ""), "answer": answer}));
                continue;
            }
            let call = format!("{}({})", sig.name, check::render_args(sig, &r.args));
            let answer = wire::render(&ty, answer);
            let _ = writeln!(text, "- `{}` = `{}`", short(&call), short(&answer));
            out.push(json!({"call": call, "answer": answer}));
        }
    }
    let failed: Vec<_> = recs
        .iter()
        .filter(|r| !matches!(r.expect, Outcome::Ok(_)))
        .collect();
    if let Some(r) = failed.first() {
        let call = format!("{}({})", sig.name, check::render_args(sig, &r.args));
        let said = r.expect.describe(sig);
        let _ = writeln!(
            text,
            "- `{}`: the original gives no answer here ({}), nor to {} of {} recorded inputs. The port may \
             leave these out only if you accept them.",
            short(&call),
            short(&said),
            failed.len(),
            recs.len()
        );
        out.push(json!({"call": call, "no_answer": said}));
    }
    text.push('\n');
    Ok(out)
}

fn wrong(s: &Strength) -> String {
    match s {
        Strength::OneAnswer { by } => format!(
            "No. It allows only one answer to each input ({by}). That is the right one if the words above \
             are what you meant.\n"
        ),
        Strength::LeavesRoom { examples, .. } => {
            let mut t = String::from(
                "**It accepts answers that the original doesn't give.** Rattle proved each of these. That can be \
                 fine, as when several answers are equally good:\n\n",
            );
            for e in examples.iter().take(EXAMPLES) {
                let _ = writeln!(
                    t,
                    "- `{}` = `{}`, where the original says `{}`",
                    short(&e.call),
                    short(&e.also),
                    short(&e.original)
                );
            }
            t
        }
        Strength::NoneFound { tried, inputs } => format!(
            "None was found: Rattle accepted none of {tried} wrong answers to {inputs} inputs. That isn't a proof \
             that there is none.\n"
        ),
        Strength::Unknown { why } => format!("Not known: {why}.\n"),
    }
}

/// Long values cut in the middle, since a phone shows some 40 letters in a line.
fn short(s: &str) -> String {
    let n = s.chars().count();
    if n <= 90 {
        return s.replace('`', "'");
    }
    let head: String = s.chars().take(60).collect();
    let tail: String = s.chars().skip(n - 24).collect();
    format!("{head} … {tail}").replace('`', "'")
}

/// The definitions in `specs/` and `lemmas/`: lines such as `abbrev pub NAME : TYPE`.
fn terms(project: &Project) -> Result<Vec<Term>> {
    let mut out: Vec<Term> = Vec::new();
    for sub in ["specs", "lemmas"] {
        for file in lint::files_under(&project.dir.join(sub)) {
            if file.extension().is_none_or(|e| e != "antt") {
                continue;
            }
            let text = std::fs::read_to_string(&file)?;
            let mut at = 0;
            for line in text.split_inclusive('\n') {
                let start = at;
                at += line.len();
                if line.starts_with([' ', '-']) || line.starts_with("from ") {
                    continue;
                }
                let Some((head, _)) = line.split_once(" :") else {
                    continue;
                };
                let head: Vec<&str> = head.split_whitespace().collect();
                let marks = ["pub", "abbrev", "unfoldable", "data", "record", "opaque"];
                let Some(name) = head.iter().find(|w| !marks.contains(w)) else {
                    continue;
                };
                if out.iter().any(|t| t.name == *name) {
                    continue;
                }
                let body = text[start..].split("\n\n").next().unwrap_or("");
                out.push(Term {
                    name: name.to_string(),
                    words: source::words_above(&text, start, "--"),
                    uses: names(body),
                });
            }
        }
    }
    Ok(out)
}

/// The names in AnTT, which may have `-`, `?` and `'` in them.
fn names(text: &str) -> HashSet<String> {
    text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '?' | '\'')))
        .map(|w| w.trim_matches('-').to_string())
        .filter(|w| !w.is_empty())
        .collect()
}

/// The terms that the clauses name, then those that these are defined with.
fn used_terms<'a>(src: &str, f: &FnItem, terms: &'a [Term]) -> Vec<&'a Term> {
    let mut known = HashSet::new();
    let mut texts: Vec<String> = f.clauses.iter().map(|c| c.body.clone()).collect();
    // What a trait's ghost members are for each type: `ghost area = { specs.square_area };`.
    let mut header = source::words(&src[f.fn_start..f.header_end])
        .into_iter()
        .collect();
    let items = source::contract_items(src, &mut header);
    texts.extend(items.into_iter().filter(|i| i.contains("ghost ")));
    for text in &texts {
        // A contract names a term through `specs`, so `leap` alone may be a parameter.
        for part in text.split("specs.").skip(1) {
            let path = part
                .split(|c: char| {
                    !(c.is_alphanumeric() || matches!(c, '_' | '-' | '?' | '\'' | '.'))
                })
                .next()
                .unwrap_or("");
            known.extend(path.rsplit('.').next().map(String::from));
        }
    }
    let mut out: Vec<&Term> = Vec::new();
    loop {
        let before = out.len();
        for t in terms {
            if known.contains(&t.name) && !out.iter().any(|o| o.name == t.name) {
                known.extend(t.uses.iter().cloned());
                out.push(t);
            }
        }
        if out.len() == before {
            return out;
        }
    }
}
