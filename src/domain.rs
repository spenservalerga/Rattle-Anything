//! Whether a port's `requires` lets in every input that the original answers.
//!
//! A `requires` narrows what the port promises, and nothing in the port's own build says by how
//! much: `requires { ⊥ }` proves any contract. The behavior checks can't tell either, since the
//! harness isn't proved and calls the port anyway. So this writes a crate with one call for each
//! recorded input and has Rattle prove it: a caller must show the callee's `requires`, so a
//! call that proves is an input the port takes. Only a build that succeeds counts, so an input
//! that Rattle can't decide is refused like one that `requires` leaves out.

use crate::check::{self, CaseRec};
use crate::project::{Project, STATE_DIR};
use crate::runner::{Outcome, tail};
use crate::runners;
use crate::sig::{Signature, Ty};
use crate::source;
use crate::wire;
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::collections::HashSet;
use std::fmt::Write;

const PACKAGE: &str = "domain";
/// Each round drops the calls that failed. A compile error can hide failed proofs, so it may
/// take a few.
const ROUNDS: usize = 8;

/// The units whose function has a `requires`, by index.
pub fn narrowed_units(project: &Project) -> Result<Vec<usize>> {
    let root = project.port_root()?;
    let src = std::fs::read_to_string(&root)?;
    let mut out = Vec::new();
    for i in 0..project.all_units().len() {
        for of in project.view(i).sig()?.functions() {
            let f =
                source::find_unit(&src, &of.name).with_context(|| root.display().to_string())?;
            if f.clauses.iter().any(|c| c.keyword == "requires") {
                out.push(i);
                break;
            }
        }
    }
    Ok(out)
}

/// What one unit's `requires` does to its recording.
pub struct Domain {
    pub unit: usize,
    /// Recorded inputs that the original answers.
    pub answered: usize,
    /// Those of them that Rattle wasn't shown to be allowed, as calls.
    pub refused: Vec<String>,
}

struct Call {
    unit: usize,
    id: u64,
    code: String,
    text: String,
}

/// Has Rattle check the recorded inputs of `units`. The second value is why nothing could be
/// checked, when the build failed for another reason than a call.
pub fn check(project: &Project, units: &[usize]) -> Result<(Vec<Domain>, Option<String>)> {
    let mut domains = Vec::new();
    let mut open: Vec<Call> = Vec::new();
    for &unit in units {
        let view = project.view(unit);
        let sig = view.sig()?;
        let mut d = Domain {
            unit,
            answered: 0,
            refused: Vec::new(),
        };
        for r in check::load_cases(&view)? {
            if !matches!(r.expect, Outcome::Ok(_)) {
                continue;
            }
            d.answered += 1;
            let text = format!("{}({})", sig.name, check::render_args(&sig, &r.args));
            match call(&sig, unit, &r) {
                Ok(code) => open.push(Call {
                    unit,
                    id: r.id,
                    code,
                    text,
                }),
                Err(_) => d.refused.push(text),
            }
        }
        domains.push(d);
    }
    let (refused, why) = unproved(project, open)?;
    for c in refused {
        if let Some(d) = domains.iter_mut().find(|d| d.unit == c.unit) {
            d.refused.push(c.text);
        }
    }
    Ok((domains, why))
}

/// Which of these inputs Rattle proves that the unit's `requires` allows. None if it couldn't be asked.
pub fn allowed(project: &Project, unit: usize, recs: &[CaseRec]) -> Result<Option<Vec<bool>>> {
    let sig = project.view(unit).sig()?;
    let mut open = Vec::new();
    for r in recs {
        if let Ok(code) = call(&sig, unit, r) {
            open.push(Call {
                unit,
                id: r.id,
                code,
                text: String::new(),
            });
        }
    }
    let asked: HashSet<u64> = open.iter().map(|c| c.id).collect();
    let (refused, why) = unproved(project, open)?;
    let refused: HashSet<u64> = refused.iter().map(|c| c.id).collect();
    Ok(why.is_none().then(|| {
        recs.iter()
            .map(|r| asked.contains(&r.id) && !refused.contains(&r.id))
            .collect()
    }))
}

/// The calls that Rattle doesn't prove, and why, when the build failed for another reason than a call.
fn unproved(project: &Project, mut open: Vec<Call>) -> Result<(Vec<Call>, Option<String>)> {
    let mut refused: Vec<Call> = Vec::new();
    let mut why = None;
    for round in 0..=ROUNDS {
        if open.is_empty() {
            break;
        }
        let log = if round == ROUNDS {
            Some("too many rounds of failures".to_string())
        } else {
            build(project, &open)?
        };
        let Some(log) = log else {
            open.clear();
            break;
        };
        let failed = named(&log);
        let (bad, rest): (Vec<Call>, Vec<Call>) = open
            .into_iter()
            .partition(|c| failed.contains(&format!("case_{}_{}", c.unit, c.id)));
        open = rest;
        if bad.is_empty() {
            // Nothing says which call it was, so none is shown.
            why = Some(tail(&log, 20));
            refused.append(&mut open);
        }
        refused.extend(bad);
    }
    refused.sort_by_key(|c| (c.unit, c.id));
    Ok((refused, why))
}

/// Builds the calls. None if every one proves, else the log.
fn build(project: &Project, calls: &[Call]) -> Result<Option<String>> {
    let dir = project.state().join(PACKAGE);
    for sub in ["src", "proofs"] {
        std::fs::create_dir_all(dir.join(sub))?;
    }
    std::fs::write(
        dir.join("BUILD.bazel"),
        "# Generated by `rattle-anything gate`: one call for each recorded input, to prove that\n\
         # the port's `requires` allows it.\n\
         load(\"@rattle//bazel:rules.bzl\", \"rattle_library\")\n\n\
         rattle_library(\n    name = \"domain\",\n    deps = [\"//:port\", \"@rattle//library/std\"],\n)\n",
    )?;
    std::fs::write(
        dir.join("proofs/Lib.antt"),
        "pub from Rattle.core.specs.Lemmas.Auto use auto as default_tactic\n",
    )?;
    let mut src =
        String::from("//! Generated by `rattle-anything gate`.\n#![targets(\"x86_64-linux\")]\n\n");
    for c in calls {
        let _ = writeln!(src, "{}", c.code);
    }
    std::fs::write(dir.join("src/lib.rt"), src)?;
    let (ok, log) =
        runners::bazel_build(&project.dir, &format!("//{STATE_DIR}/{PACKAGE}:{PACKAGE}"))?;
    Ok((!ok).then_some(log))
}

/// The names in a build's errors: in a message, or in the source line it quotes.
pub fn named(log: &str) -> HashSet<String> {
    log.lines()
        .skip_while(|l| !l.starts_with("error"))
        .flat_map(|l| l.split(|c: char| c != '_' && !c.is_alphanumeric()))
        .map(String::from)
        .collect()
}

/// A function, on one line, that calls the port with a case's arguments.
fn call(sig: &Signature, unit: usize, r: &CaseRec) -> Result<String> {
    if r.args.len() != sig.params.len() {
        bail!("case {} has {} arguments", r.id, r.args.len());
    }
    let mut lets = String::new();
    let mut args = Vec::new();
    for (i, (p, v)) in sig.params.iter().zip(&r.args).enumerate() {
        if p.mutable {
            let owned = p.ty.owned();
            let _ = write!(
                lets,
                "let mut a{i}: {} = {}; ",
                owned.rust("port"),
                literal(&owned, v, "port::")?
            );
            args.push(match &p.ty {
                Ty::List { borrowed: true, .. } => format!("a{i}.as_mut_slice()"),
                _ => format!("&mut a{i}"),
            });
        } else {
            args.push(literal(&p.ty, v, "port::")?);
        }
    }
    Ok(format!(
        "pub fn case_{unit}_{}() {{ {lets}let _r = port::{}{}({}); }}",
        r.id,
        sig.name,
        sig.turbofish("port"),
        args.join(", ")
    ))
}

/// A recorded value as an expression of its type, with structs and enums named under `prefix`.
pub fn literal(ty: &Ty, v: &Value, prefix: &str) -> Result<String> {
    // The wire format's own checks, so a value of the wrong shape is an error here too.
    wire::encode(ty, v)?;
    let list = |elem: &Ty| -> Result<String> {
        let items = v.as_array().context("a list")?;
        let items: Result<Vec<String>> = items.iter().map(|x| literal(elem, x, prefix)).collect();
        Ok(items?.join(", "))
    };
    let fields = |fs: &[(String, Ty)], vs: &[&Value], named: bool| -> Result<String> {
        let mut out = Vec::new();
        for ((name, t), x) in fs.iter().zip(vs) {
            let x = literal(t, x, prefix)?;
            out.push(if named { format!("{name}: {x}") } else { x });
        }
        Ok(out.join(", "))
    };
    Ok(match ty {
        Ty::Int(k) => format!("{v}{}", k.name()),
        Ty::Bool => v.to_string(),
        Ty::F64 => {
            let f = wire::f64_of(v)?;
            if f.is_nan() {
                "f64::NAN".into()
            } else if f == f64::INFINITY {
                "f64::INFINITY".into()
            } else if f == f64::NEG_INFINITY {
                "f64::NEG_INFINITY".into()
            } else {
                format!("{f:?}f64")
            }
        }
        Ty::Char => format!(
            "'\\u{{{:x}}}'",
            v.as_str()
                .and_then(|s| s.chars().next())
                .context("a char")? as u32
        ),
        Ty::Str { borrowed } => {
            let mut s = String::from("\"");
            for c in v.as_str().context("a string")?.chars() {
                if (c == ' ' || c.is_ascii_graphic()) && c != '"' && c != '\\' {
                    s.push(c);
                } else {
                    let _ = write!(s, "\\u{{{:x}}}", c as u32);
                }
            }
            s.push('"');
            if *borrowed {
                s
            } else {
                format!("String::from({s})")
            }
        }
        Ty::List {
            elem,
            borrowed: true,
            vec_ref: false,
        } => format!("&[{}]", list(elem)?),
        Ty::List { elem, borrowed, .. } => {
            let items = list(elem)?;
            let owned = if items.is_empty() {
                "Vec::new()".to_string()
            } else {
                format!("vec![{items}]")
            };
            if *borrowed {
                format!("&{owned}")
            } else {
                owned
            }
        }
        Ty::Array { elem, .. } => format!("[{}]", list(elem)?),
        Ty::Option(_) if v.is_null() => "None".into(),
        Ty::Option(t) => format!("Some({})", literal(t, v, prefix)?),
        Ty::Result(ok, err) => match (v.get("ok"), v.get("err")) {
            (Some(x), _) => format!("Ok({})", literal(ok, x, prefix)?),
            (None, Some(x)) => format!("Err({})", literal(err, x, prefix)?),
            _ => bail!("not a result: {v}"),
        },
        Ty::Tuple(ts) => {
            let items = v.as_array().context("a tuple")?;
            let items: Result<Vec<String>> = ts
                .iter()
                .zip(items)
                .map(|(t, x)| literal(t, x, prefix))
                .collect();
            format!("({})", items?.join(", "))
        }
        Ty::Struct { name, fields: fs } => {
            let vs: Vec<&Value> = fs.iter().filter_map(|(n, _)| v.get(n)).collect();
            format!("{prefix}{name} {{ {} }}", fields(fs, &vs, true)?)
        }
        Ty::Enum { name, variants } => {
            let (i, vs) = wire::enum_parts(name, variants, v)?;
            let var = &variants[i];
            let inner = fields(&var.fields, &vs, var.named)?;
            if var.fields.is_empty() {
                format!("{prefix}{name}::{}", var.name)
            } else if var.named {
                format!("{prefix}{name}::{} {{ {inner} }}", var.name)
            } else {
                format!("{prefix}{name}::{}({inner})", var.name)
            }
        }
        Ty::Ref(t) => format!("&{}", literal(t, v, prefix)?),
        Ty::Var { stands, .. } => literal(stands, v, prefix)?,
        Ty::Unit => "()".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rec(args: Value) -> CaseRec {
        CaseRec {
            id: 7,
            args: args.as_array().unwrap().clone(),
            expect: Outcome::Ok(json!(0)),
            source: "given".into(),
        }
    }

    #[test]
    fn calls_with_every_kind_of_argument() {
        let env = crate::sig::parse_decls(&[
            "struct P { a: u8, b: i32 }".to_string(),
            "enum E { Unit, Tup(u8, i32), Rec { q: bool } }".to_string(),
        ])
        .unwrap();
        let line = |sig: &str, args: Value| {
            let sig = Signature::parse_with(sig, &env).unwrap();
            let s = call(&sig, 0, &rec(args)).unwrap();
            s.strip_prefix("pub fn case_0_7() { ")
                .and_then(|s| s.strip_suffix(" }"))
                .unwrap()
                .to_string()
        };
        assert_eq!(
            line("fn f(a: i64, b: f64) -> u8", json!([-5, "1.5"])),
            "let _r = port::f(-5i64, 1.5f64);"
        );
        assert_eq!(
            line(
                "fn f(a: &str, b: String, c: char) -> u8",
                json!(["a\"\né", "hi", "A"])
            ),
            r#"let _r = port::f("a\u{22}\u{a}\u{e9}", String::from("hi"), '\u{41}');"#
        );
        assert_eq!(
            line(
                "fn f(a: &[u32], b: Vec<u8>, c: Vec<u8>, d: [u8; 2]) -> u8",
                json!([[1, 2], [], [3], [4, 5]])
            ),
            "let _r = port::f(&[1u32, 2u32], Vec::new(), vec![3u8], [4u8, 5u8]);"
        );
        assert_eq!(
            line(
                "fn f(a: Option<u8>, b: Option<u8>, c: (u8, bool)) -> u8",
                json!([null, 3, [4, true]])
            ),
            "let _r = port::f(None, Some(3u8), (4u8, true));"
        );
        assert_eq!(
            line(
                "fn f(a: &P, b: E, c: &E, d: E) -> u8",
                json!([{"a": 1, "b": -2}, "Unit", {"Tup": [1, 2]}, {"Rec": {"q": true}}])
            ),
            "let _r = port::f(&port::P { a: 1u8, b: -2i32 }, port::E::Unit, &port::E::Tup(1u8, 2i32), port::E::Rec { q: true });"
        );
        assert_eq!(
            line(
                "fn f(a: &mut Vec<u32>, b: &mut [u8]) -> u8",
                json!([[1], [2]])
            ),
            "let mut a0: Vec<u32> = vec![1u32]; let mut a1: Vec<u8> = vec![2u8]; let _r = port::f(&mut a0, a1.as_mut_slice());"
        );
    }

    #[test]
    fn errors_name_calls() {
        let log = "INFO: case_9_9\nerror: `case_0_12` has goals that its tactic doesn't prove\n  --> x:1\n3 | pub fn case_1_4() { }\nerror: `other` has goals\n";
        let names = named(log);
        assert!(names.contains("case_0_12") && names.contains("case_1_4"));
        assert!(!names.contains("case_9_9"));
        assert!(named("ERROR: no such package\n").is_empty());
    }
}
