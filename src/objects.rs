//! Trait objects. Rattle has `Box<dyn Shape>`, but promises nothing of when a call through one
//! ends once the trait has a contract, so such a port could never be total. A port is generic over
//! the trait instead, and proved once for every type that has it. An enum of the original's
//! implementors, `AnyShape`, has the trait too: it stands for the parameter in the recorded cases,
//! which mix them, and carries a mixed list in the port. The original still gets its own objects.

use crate::generics::{Bounded, Generic, Member};
use crate::sig::{Param, Signature, StructDecl, Ty, is_ident, parse_ty_in, split_top};
use crate::source::{self, collapse, mask, matching, top_items};
use anyhow::{Result, bail};
use std::fmt::Write;

/// The enum of a trait's implementors.
pub fn any(name: &str) -> String {
    format!("Any{name}")
}

/// Whether a type is such an enum: `enum AnyShape { Square(Square), Rect(Rect) }`.
pub fn is_any(ty: &Ty) -> bool {
    let Ty::Enum { name, variants } = ty else {
        return false;
    };
    name.len() > 3
        && name.starts_with("Any")
        && variants.iter().all(|v| {
            !v.named
                && matches!(v.fields.as_slice(),
                    [(_, Ty::Struct { name, .. } | Ty::Enum { name, .. })] if *name == v.name)
        })
}

/// A method of a trait, or of a Python or TypeScript base class.
struct Method {
    name: String,
    /// `fn area(&self, scale: u32) -> u32`
    header: String,
    /// Its other parameters and its result, when plain values: then a contract can speak of it.
    plain: Option<(Vec<Param>, Ty)>,
    /// The trait gives it a body, which an implementor may replace.
    default: bool,
}

/// `trait Shape` as the original has it, and the types that implement it.
struct Object {
    methods: Vec<Method>,
    /// Each with the text of its impl's methods, for a Rust original.
    kinds: Vec<(String, Vec<(String, String)>)>,
}

/// The items of a block, each with its text and the text without comments and strings.
fn items_in(src: &str, open: usize, close: usize) -> Vec<(String, String)> {
    let block = &src[open + 1..close];
    let code = mask(block);
    top_items(&code)
        .into_iter()
        .map(|(s, e)| (block[s..e].trim().to_string(), collapse(&code[s..e])))
        .collect()
}

/// `fn NAME(..) -> T` of an item in a trait or an impl, up to its body or `;`.
fn method_header(text: &str) -> Option<(String, String)> {
    let at = source::find_word(text, "fn", 0)?;
    let end = text[at..].find(['{', ';']).map_or(text.len(), |e| at + e);
    let header = collapse(&text[at..end]);
    let name: String = header[3..]
        .chars()
        .take_while(|c| *c == '_' || c.is_alphanumeric())
        .collect();
    (!name.is_empty()).then_some((name, header))
}

/// A method's parameters after its receiver, and its result, if all are plain values.
fn plain(header: &str, env: &[StructDecl]) -> Option<(Vec<Param>, Ty)> {
    let open = header.find('(')?;
    let close = matching(header, open)?;
    let mut params = split_top(&header[open + 1..close], ',').into_iter();
    if collapse(params.next()?.trim()) != "&self" || header[..open].contains('<') {
        return None;
    }
    let rest: Vec<String> = params.filter(|p| !p.trim().is_empty()).collect();
    let text = format!("fn m({}){}", rest.join(","), &header[close + 1..]);
    let sig = Signature::parse_with(&text, env).ok()?;
    let mut types = Vec::new();
    sig.ret.collect_structs(&mut types);
    for p in &sig.params {
        p.ty.collect_structs(&mut types);
    }
    // A clause sees only the prelude's types.
    let ok = types.is_empty() && sig.ret != Ty::Unit && sig.params.iter().all(|p| !p.mutable);
    ok.then_some((sig.params, sig.ret))
}

fn word_after<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    let at = source::find_word(text, word, 0)? + word.len();
    text[at..]
        .trim_start()
        .split(|c: char| c != '_' && !c.is_alphanumeric())
        .next()
        .filter(|w| !w.is_empty())
}

fn rust_object(src: &str, name: &str, env: &[StructDecl]) -> Option<Object> {
    let code = mask(src);
    let mut methods = None;
    let mut kinds: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for (start, end) in top_items(&code) {
        let item = &code[start..end];
        let Some(open) = item.find('{').map(|o| start + o) else {
            continue;
        };
        let Some(close) = matching(&code, open) else {
            continue;
        };
        let head = collapse(&code[start..open]);
        if word_after(&head, "trait") == Some(name) {
            methods = Some(
                items_in(src, open, close)
                    .iter()
                    .filter_map(|(_, code)| {
                        let (name, header) = method_header(code)?;
                        Some(Method {
                            plain: plain(&header, env),
                            default: code.contains('{'),
                            name,
                            header,
                        })
                    })
                    .collect(),
            );
        } else if let Some((of, ty)) = head.split_once(" for ") {
            let of = of.rsplit([' ', ':']).next().unwrap_or("");
            let is_impl = source::find_word(&head, "impl", 0).is_some();
            if is_impl && of == name && is_ident(ty.trim()) {
                let bodies = items_in(src, open, close)
                    .into_iter()
                    .filter_map(|(text, code)| Some((method_header(&code)?.0, text)))
                    .collect();
                kinds.push((ty.trim().to_string(), bodies));
            }
        }
    }
    Some(Object {
        methods: methods?,
        kinds,
    })
}

/// `class Name(A, B):`, and its bases.
fn python_bases(src: &str) -> Vec<(String, Vec<String>)> {
    let class = |l: &str| -> Option<(String, Vec<String>)> {
        let rest = l.strip_prefix("class ")?;
        let end = rest.find(['(', ':'])?;
        let bases = rest[end..]
            .strip_prefix('(')
            .and_then(|r| r.split(')').next())
            .unwrap_or("");
        let last = |b: &str| b.trim().rsplit('.').next().unwrap_or("").to_string();
        Some((
            rest[..end].trim().to_string(),
            bases.split(',').map(last).collect(),
        ))
    };
    src.lines().filter_map(class).collect()
}

/// `class Name implements A, B {`, and what it extends or implements.
fn ts_bases(src: &str) -> Vec<(String, Vec<String>)> {
    let code = mask(src);
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = source::find_word(&code, "class", from) {
        from = at + 5;
        let Some(open) = code[at..].find('{') else {
            break;
        };
        let head = collapse(&code[from..at + open]);
        let mut words = head.split([' ', ',']).filter(|w| !w.is_empty());
        let Some(name) = words.next() else { continue };
        out.push((name.to_string(), words.map(String::from).collect()));
    }
    out
}

/// The methods that the first implementor gives, whose types say what the class's do.
fn class_object(lang: &str, src: &str, name: &str, env: &[StructDecl]) -> Option<Object> {
    let classes = if lang == "python" {
        python_bases(src)
    } else {
        ts_bases(src)
    };
    if lang == "python" && !classes.iter().any(|(c, _)| c == name) {
        return None;
    }
    let kinds: Vec<(String, Vec<(String, String)>)> = classes
        .iter()
        .filter(|(c, bases)| c != name && bases.iter().any(|b| b == name))
        .map(|(c, _)| (c.clone(), vec![]))
        .collect();
    let first = &kinds.first()?.0;
    let methods = method_names(lang, src, name)
        .into_iter()
        .filter_map(|m| {
            let s = crate::sig::infer(lang, src, &format!("{first}.{m}"), env)
                .ok()?
                .sig;
            let params: Vec<String> = s.params[1..]
                .iter()
                .map(|p| format!(", {}: {}", p.name, p.ty_text()))
                .collect();
            let ret = match &s.ret {
                Ty::Unit => String::new(),
                t => format!(" -> {t}"),
            };
            let header = format!("fn {m}(&self{}){ret}", params.join(""));
            Some(Method {
                plain: plain(&header, env),
                default: false,
                name: m,
                header,
            })
        })
        .collect();
    Some(Object { methods, kinds })
}

/// The methods that a Python class or a TypeScript interface or abstract class declares.
fn method_names(lang: &str, src: &str, name: &str) -> Vec<String> {
    let ident = |t: &str| -> String {
        t.chars()
            .take_while(|c| *c == '_' || c.is_ascii_alphanumeric())
            .collect()
    };
    let mut out = Vec::new();
    if lang == "python" {
        let mut inside = false;
        for l in src.lines() {
            if let Some(rest) = l.strip_prefix("class ") {
                inside = ident(rest) == name;
            } else if inside && let Some(rest) = l.trim_start().strip_prefix("def ") {
                out.push(ident(rest));
            } else if !l.is_empty() && !l.starts_with([' ', '\t', '#', '@', ')']) {
                inside = false;
            }
        }
    } else {
        let code = mask(src);
        let open = ["interface", "class"].iter().find_map(|kw| {
            let mut from = 0;
            while let Some(at) = source::find_word(&code, kw, from) {
                from = at + kw.len();
                if ident(code[from..].trim_start()) == name {
                    return code[from..].find('{').map(|o| from + o);
                }
            }
            None
        });
        if let Some(open) = open
            && let Some(close) = matching(&code, open)
        {
            for part in code[open + 1..close].split([';', '\n', '}']) {
                let t = part.trim().trim_start_matches("abstract ");
                let n = ident(t);
                if !n.is_empty() && t[n.len()..].starts_with('(') {
                    out.push(n);
                }
            }
        }
    }
    out.retain(|m| !m.starts_with("__") && m != "constructor");
    out
}

fn object(lang: &str, src: &str, name: &str, env: &[StructDecl]) -> Option<Object> {
    match lang {
        "rust" => rust_object(src, name, env),
        "python" | "typescript" | "javascript" => class_object(lang, src, name, env),
        _ => None,
    }
}

/// `text` with each `Box<dyn X>` and `&dyn X` as a parameter that is `X`, and those parameters:
/// `(S, Shape)`. `text` is a signature.
fn without_dyn(text: &str, src: &str) -> Result<(String, Vec<(String, String)>)> {
    let mut text = collapse(text);
    let mut vars: Vec<(String, String)> = Vec::new();
    while let Some(at) = source::find_word(&text, "dyn", 0) {
        let after = &text[at + 3..];
        let end = after.find([',', '>', ')', ']', '{']).unwrap_or(after.len());
        let bounds = after[..end].trim();
        let of = bounds.split('+').next().unwrap_or("").trim();
        let of = of.rsplit("::").next().unwrap_or(of).to_string();
        if !is_ident(&of) || source::find_word(&mask(src), &format!("trait {of}"), 0).is_none() {
            bail!(
                "`dyn {bounds}` can't be bridged: only an object of a plain trait that the original's file declares"
            );
        }
        let before = text[..at].trim_end();
        if text[..at]
            .rfind("->")
            .is_some_and(|r| r > 0 && text[..r].ends_with([')', ' ']))
        {
            bail!("a trait object as a result (`dyn {of}`) can't be compared: return what it says");
        }
        if before.ends_with("&mut") || before.ends_with("&mut (") {
            bail!(
                "`&mut dyn {of}` can't be bridged yet: give a signature that is generic, `<S: {of}>(.., x: &mut S)`, and wrap the original to match"
            );
        }
        let var = match vars.iter().find(|(_, t)| *t == of) {
            Some((v, _)) => v.clone(),
            None => {
                let v = fresh(&of, &text);
                vars.push((v.clone(), of.clone()));
                v
            }
        };
        let (start, stop) = if before.ends_with("Box<") {
            (before.len() - 4, at + 3 + end + 1)
        } else if before.ends_with("&(") {
            (before.len() - 1, at + 3 + end + 1)
        } else if before.ends_with('&') || before.ends_with(char::is_alphanumeric) {
            (at, at + 3 + end)
        } else {
            bail!("`dyn {of}` is bridged in a `Box` or behind a `&`");
        };
        text.replace_range(start..stop, &var);
    }
    Ok((text, vars))
}

/// A name for the parameter: the trait's first letter, unless the signature has it.
fn fresh(of: &str, text: &str) -> String {
    let first: String = of.chars().take(1).collect::<String>().to_uppercase();
    let words = source::words(text);
    [
        first.clone(),
        "T".into(),
        "U".into(),
        format!("{first}{first}"),
    ]
    .into_iter()
    .find(|v| !words.contains(v))
    .unwrap_or_else(|| format!("{of}T"))
}

/// The signature `text` with its trait objects as type parameters, and in `env` what stands for
/// each parameter whose bound is a trait of the original's.
pub fn as_parameters(
    text: &str,
    lang: &str,
    src: &str,
    env: &mut Vec<StructDecl>,
) -> Result<String> {
    let (text, vars) = without_dyn(text, src)?;
    let mut text = text;
    if !vars.is_empty() {
        let Some(open) = text.find('(') else {
            bail!("missing `(` in signature");
        };
        let vars: Vec<String> = vars.iter().map(|(v, t)| format!("{v}: {t}")).collect();
        text = match text[..open].find('<') {
            Some(_) => {
                let close = text[..open].rfind('>').unwrap_or(open);
                format!("{}, {}{}", &text[..close], vars.join(", "), &text[close..])
            }
            None => format!("{}<{}>{}", &text[..open], vars.join(", "), &text[open..]),
        };
    }
    let (_, all) = crate::generics::split(&text)?;
    for (v, bounds) in &all {
        for b in bounds {
            if env.iter().any(|d| d.name == *v && d.alias.is_some()) {
                break;
            }
            if let Some(stands) = stand_in(lang, src, b, !vars.is_empty(), env)? {
                env.insert(0, StructDecl::alias(v, &stands));
            }
        }
    }
    Ok(text)
}

/// Where a Python or TypeScript function's name ends: after `def f`, `function f` or `f =`.
fn header_at(lang: &str, code: &str, function: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(at) = source::find_word(code, function, from) {
        from = at + function.len();
        let before = code[..at].trim_end();
        let word = if lang == "python" { "def" } else { "function" };
        if before.ends_with(word) {
            return Some(from);
        }
        let after = code[from..].trim_start();
        if lang != "python" && after.starts_with('=') && !after.starts_with("==") {
            let start = code.len() - after.len() + 1;
            let value = code[start..].trim_start();
            let start = code.len() - value.len();
            if value.starts_with(['<', '(']) {
                return Some(start);
            }
        }
    }
    None
}

/// A Python or TypeScript source with each base class in `function`'s header as a type parameter,
/// and without the header's own list of those. With it, the parameters with their bounds, and in
/// `env` what stands for them.
pub fn classes_as_parameters(
    lang: &str,
    src: &str,
    function: &str,
    env: &mut Vec<StructDecl>,
) -> Result<(String, Bounded)> {
    let mut vars: Bounded = Vec::new();
    let mut text = src.to_string();
    let code = mask(src);
    let Some(name_end) = header_at(lang, &code, function) else {
        return Ok((text, vars));
    };
    // `def last[T: Shape](` and `function last<T extends Shape>(`.
    let start = name_end + (code[name_end..].len() - code[name_end..].trim_start().len());
    let list_end = match code[start..].chars().next() {
        Some('[') => matching(&code, start),
        Some('<') => crate::generics::angle_end(&code, start),
        _ => None,
    };
    let list = list_end.map_or("", |end| &src[start + 1..end]);
    let mut own: Vec<(String, String)> = split_top(list, ',')
        .iter()
        .filter(|p| !p.trim().is_empty())
        .map(|p| {
            let p = p.split('=').next().unwrap_or(p);
            let (name, bound) = p
                .split_once(':')
                .or_else(|| p.split_once(" extends "))
                .unwrap_or((p, ""));
            (name.trim().to_string(), bound.trim().to_string())
        })
        .collect();
    let from = list_end.map_or(name_end, |end| end + 1);
    let Some(open) = code[from..].find('(').map(|o| from + o) else {
        return Ok((text, vars));
    };
    let Some(close) = matching(&code, open) else {
        return Ok((text, vars));
    };
    let mut header = src[open..=close].to_string();
    // `T = TypeVar("T", bound=Shape)`
    if lang == "python" {
        for w in source::words(&header) {
            let made = src
                .lines()
                .filter_map(|l| l.strip_prefix(w.as_str())?.trim_start().strip_prefix('='))
                .map(|l| l.trim_start().trim_start_matches("typing."))
                .find_map(|l| l.strip_prefix("TypeVar("));
            let Some(made) = made else { continue };
            let args = split_top(made.split(')').next().unwrap_or(""), ',');
            let named = args.iter().find_map(|a| a.trim().strip_prefix("bound="));
            let bound = match named {
                Some(b) => b.trim().trim_matches(['"', '\'']).to_string(),
                None if args.len() > 1 => args[1..].join(",").trim().to_string(),
                None => String::new(),
            };
            own.push((w, bound));
        }
    }
    for (v, bound) in own {
        let bounds = if bound.is_empty() {
            // Both languages can compare any two values.
            vec!["PartialEq".to_string()]
        } else if is_ident(&bound) && object(lang, src, &bound, env).is_some() {
            vec![bound.clone()]
        } else {
            bail!(
                "the type parameter `{v}` is one of `{bound}`, which no Rust bound says: give the signature, such as --sig \"fn {function}<{v}: PartialEq>(xs: &[{v}]) -> bool\""
            );
        };
        if !env.iter().any(|d| d.name == v && d.alias.is_some()) {
            let stands = match bound.as_str() {
                "" => crate::generics::STAND_IN.to_string(),
                b => stand_in(lang, src, b, true, env)?.unwrap_or_default(),
            };
            env.insert(0, StructDecl::alias(&v, &stands));
        }
        vars.push((v, bounds));
    }
    for w in source::words(&header) {
        let known = env.iter().any(|d| d.name == w);
        if known || !w.starts_with(|c: char| c.is_ascii_uppercase()) {
            continue;
        }
        let Some(stands) = stand_in(lang, src, &w, true, env).ok().flatten() else {
            continue;
        };
        let v = fresh(&w, &src[open..=close]);
        env.insert(0, StructDecl::alias(&v, &stands));
        header = crate::sig::replace_word(&header, &w, &v);
        vars.push((v, vec![w]));
    }
    text.replace_range(open..=close, &header);
    if list_end.is_some() {
        text.replace_range(start..open, "");
    }
    Ok((text, vars))
}

/// The type that stands for one which has the trait `name`: the enum of all that do, or for a
/// generic Rust original, which takes one type at a time, the first.
fn stand_in(
    lang: &str,
    src: &str,
    name: &str,
    mixes: bool,
    env: &mut Vec<StructDecl>,
) -> Result<Option<String>> {
    let Some(o) = object(lang, src, name, env) else {
        return Ok(None);
    };
    let kinds: Vec<&str> = o
        .kinds
        .iter()
        .map(|(k, _)| k.as_str())
        .filter(|k| parse_ty_in(k, env).is_ok())
        .collect();
    if kinds.is_empty() {
        bail!(
            "no type in the original's file implements `{name}` and has plain named fields: say which one stands for it with --types"
        );
    }
    if lang == "rust" && !mixes {
        return Ok(Some(kinds[0].to_string()));
    }
    let any = any(name);
    if !env.iter().any(|d| d.name == any) {
        let variants: Vec<String> = kinds.iter().map(|k| format!("{k}({k})")).collect();
        env.extend(crate::sig::parse_structs(&format!(
            "enum {any} {{ {} }}",
            variants.join(", ")
        )));
    }
    Ok(Some(any))
}

/// What the original's implementors are that a bridged signature leaves out.
pub fn left_out(sig: &Signature, lang: &str, src: &str) -> Vec<String> {
    let mut out = Vec::new();
    for v in sig.vars() {
        let Ty::Enum { variants, .. } = &v.stands else {
            continue;
        };
        for b in v.bounds.iter().filter(|_| is_any(&v.stands)) {
            let Some(o) = object(lang, src, b, &[]) else {
                continue;
            };
            for (k, _) in &o.kinds {
                if !variants.iter().any(|x| x.name == *k) {
                    out.push(format!(
                        "`{k}` has `{b}` too, but not plain named fields, so the cases leave it out"
                    ));
                }
            }
        }
    }
    out
}

/// Whether `name` is an implementor in the enum that stands for a type parameter.
pub fn is_kind(sig: &Signature, name: &str) -> bool {
    sig.vars()
        .iter()
        .any(|v| is_any(&v.stands) && kinds_of(&v.stands).iter().any(|k| k == name))
}

/// The kinds behind a type parameter: an enum's, or the one struct.
fn kinds_of(ty: &Ty) -> Vec<String> {
    match ty {
        Ty::Enum { variants, .. } if is_any(ty) => {
            variants.iter().map(|v| v.name.clone()).collect()
        }
        Ty::Struct { name, .. } | Ty::Enum { name, .. } => vec![name.clone()],
        _ => vec![],
    }
}

/// The spec of a method for a type: `square_area`.
fn spec_name(ty: &str, method: &str) -> String {
    crate::sig::method_unit(ty, method)
}

/// The traits that the signature's parameters need and `existing` (the port's text) lacks, with
/// their impls. `mark` is the level's mark on a method. With `contracts`, each method has a ghost
/// member that says what it returns, which contracts go by.
pub fn port_items(
    sig: &Signature,
    lang: &str,
    src: Option<&str>,
    env: &[StructDecl],
    mark: &str,
    contracts: bool,
    existing: &str,
) -> String {
    let mut s = String::new();
    let Some(src) = src else { return s };
    for v in sig.vars() {
        for b in &v.bounds {
            if source::find_word(&mask(existing), &format!("trait {b}"), 0).is_some() {
                continue;
            }
            let Some(o) = object(lang, src, b, env) else {
                continue;
            };
            let ghost = |m: &Method| contracts && !m.default && m.plain.is_some();
            // The trait, with its methods' defaults from a Rust original.
            let _ = writeln!(s, "pub trait {b} {{");
            for (i, m) in o.methods.iter().enumerate() {
                if i > 0 {
                    s.push('\n');
                }
                if let (true, Some((params, ret))) = (ghost(m), &m.plain) {
                    let mut tys = vec!["Self".to_string()];
                    tys.extend(params.iter().map(|p| p.ty.antt()));
                    tys.push(ret.antt());
                    let _ = writeln!(s, "    /// What `{}` returns.", m.name);
                    let _ = writeln!(s, "    ghost {}: {{ {} }};\n", m.name, tys.join(" → "));
                    let args: Vec<String> = params
                        .iter()
                        .map(|p| {
                            let now = if p.ty.is_borrowed() { ".now" } else { "" };
                            format!(" {}{now}", p.name)
                        })
                        .collect();
                    let _ = writeln!(s, "    {}", m.header);
                    let _ = writeln!(
                        s,
                        "        ensures {{ result ≡ {} self.now{} }};",
                        m.name,
                        args.join("")
                    );
                } else if m.default {
                    let _ = writeln!(s, "    {}", default_text(src, b, &m.name));
                } else {
                    let _ = writeln!(s, "    {};", m.header);
                }
            }
            s.push_str("}\n\n");
            let mut impls = String::new();
            let is_any = is_any(&v.stands);
            for k in kinds_of(&v.stands) {
                let _ = writeln!(impls, "impl {b} for {k} {{");
                let bodies = o.kinds.iter().find(|(n, _)| *n == k).map(|(_, b)| b);
                let mut first = true;
                for m in &o.methods {
                    let body = bodies.and_then(|b| b.iter().find(|(n, _)| *n == m.name));
                    if m.default && body.is_none() {
                        continue;
                    }
                    if !std::mem::take(&mut first) {
                        impls.push('\n');
                    }
                    if ghost(m) {
                        let _ = writeln!(
                            impls,
                            "    ghost {} = {{ specs.{} }};\n",
                            m.name,
                            spec_name(&k, &m.name)
                        );
                    }
                    let _ = write!(impls, "{}", indent_mark(mark));
                    match body {
                        Some((_, text)) => {
                            let _ = writeln!(impls, "    {text}");
                        }
                        None => {
                            let _ = writeln!(
                                impls,
                                "    {} {{\n        todo!(\"port {k}.{} from the original\")\n    }}",
                                m.header, m.name
                            );
                        }
                    }
                }
                impls.push_str("}\n\n");
            }
            if is_any && let Ty::Enum { name, variants } = &v.stands {
                let _ = writeln!(impls, "impl {b} for {name} {{");
                for (i, m) in o.methods.iter().enumerate() {
                    if i > 0 {
                        impls.push('\n');
                    }
                    if ghost(m) {
                        let _ = writeln!(
                            impls,
                            "    ghost {} = {{ specs.{} }};\n",
                            m.name,
                            spec_name(name, &m.name)
                        );
                    }
                    let _ = write!(impls, "{}", indent_mark(mark));
                    let _ = writeln!(impls, "    {} {{", m.header);
                    let args = argument_names(&m.header).join(", ");
                    if m.header.contains("self") {
                        impls.push_str("        match self {\n");
                        for var in variants {
                            let _ = writeln!(
                                impls,
                                "            {name}::{}(it) => it.{}({args}),",
                                var.name, m.name
                            );
                        }
                        impls.push_str("        }\n");
                    } else {
                        let _ = writeln!(
                            impls,
                            "        todo!(\"`{}` says nothing of which {b} it is for\")",
                            m.name
                        );
                    }
                    impls.push_str("    }\n");
                }
                impls.push_str("}\n\n");
            }
            s.push_str(&impls);
        }
    }
    s
}

fn indent_mark(mark: &str) -> String {
    if mark.is_empty() {
        String::new()
    } else {
        format!("    {mark}\n")
    }
}

/// The names of a method's parameters after its receiver.
fn argument_names(header: &str) -> Vec<String> {
    let Some(open) = header.find('(') else {
        return vec![];
    };
    let close = matching(header, open).unwrap_or(header.len());
    split_top(&header[open + 1..close], ',')
        .iter()
        .skip(1)
        .filter_map(|p| Some(p.split_once(':')?.0.trim().to_string()))
        .collect()
}

/// A trait's method with its default body, as the original has it.
fn default_text(src: &str, name: &str, method: &str) -> String {
    let code = mask(src);
    for (start, end) in top_items(&code) {
        let item = &code[start..end];
        let Some(open) = item.find('{').map(|o| start + o) else {
            continue;
        };
        if word_after(&code[start..open], "trait") != Some(name) {
            continue;
        }
        let close = matching(&code, open).unwrap_or(end);
        for (text, code) in items_in(src, open, close) {
            if method_header(&code).is_some_and(|(n, _)| n == method) {
                return text;
            }
        }
    }
    String::new()
}

/// The ghost members of the traits in a port's text that the signature's parameters have, for
/// its contract: `S-Shape.area : S → ℕ`.
pub fn learn(sig: &mut Signature, port: &str) {
    let Some(g) = &mut sig.generic else { return };
    let Generic { vars, traits, .. } = &mut **g;
    traits.clear();
    let code = mask(port);
    for (start, end) in top_items(&code) {
        let Some(open) = code[start..end].find('{').map(|o| start + o) else {
            continue;
        };
        let Some(name) = word_after(&code[start..open], "trait") else {
            continue;
        };
        for v in vars.iter().filter(|v| v.bounds.iter().any(|b| b == name)) {
            let mut from = open;
            while let Some(at) = source::find_word(&code[..end], "ghost", from) {
                from = at + 5;
                let rest = &port[from..end];
                let (Some(colon), Some(o)) = (rest.find(':'), rest.find('{')) else {
                    break;
                };
                let Some(c) = matching(&code, from + o) else {
                    break;
                };
                let member = rest[..colon].trim();
                if !is_ident(member) {
                    continue;
                }
                let ty = port[from + o + 1..c].trim();
                let ty: Vec<String> = ty
                    .split(' ')
                    .map(|w| {
                        if w == "Self" {
                            v.name.clone()
                        } else {
                            w.into()
                        }
                    })
                    .collect();
                traits.push(Member {
                    clause: format!("{}-{name}.{member}", v.name),
                    ty: ty.join(" "),
                    name: member.to_string(),
                });
            }
        }
    }
}

/// The specs that the impls' ghost members name, to fill in: one for each implementor, and the
/// enum's, which picks among them. `existing` is the specs' text, `port` the port's.
pub fn spec_todos(sig: &Signature, port: &str, existing: &str) -> String {
    let mut s = String::new();
    let mut sig = sig.clone();
    learn(&mut sig, port);
    let Some(g) = &sig.generic else { return s };
    for v in &g.vars {
        for m in g.traits.iter().filter(|m| {
            m.clause
                .strip_prefix(&format!("{}-", v.name))
                .is_some_and(|r| v.bounds.iter().any(|b| r.starts_with(&format!("{b}."))))
        }) {
            let of = |ty: &str| {
                let words: Vec<&str> =
                    m.ty.split(' ')
                        .map(|w| if w == v.name { ty } else { w })
                        .collect();
                words.join(" ")
            };
            // Arguments after the value itself.
            let count = m.ty.matches(" → ").count().saturating_sub(1);
            let args: String = (0..count).map(|i| format!(" a{i}")).collect();
            let kinds = kinds_of(&v.stands);
            let mut lines = Vec::new();
            for k in &kinds {
                let name = spec_name(k, &m.name);
                if port.contains(&format!("specs.{name} "))
                    && !existing.contains(&format!("abbrev pub {name} "))
                {
                    // The enum's variant of the same name hides the type's.
                    let ty = if is_any(&v.stands) {
                        format!("{k}-Type")
                    } else {
                        k.clone()
                    };
                    lines.push(format!("abbrev pub {name} : {}", of(&ty)));
                    lines.push(format!("{name} it{args} = ?"));
                    lines.push(String::new());
                }
            }
            if is_any(&v.stands)
                && let Ty::Enum { name: any, .. } = &v.stands
            {
                let name = spec_name(any, &m.name);
                if !existing.contains(&format!("abbrev pub {name} ")) {
                    lines.push(format!("abbrev pub {name} : {}", of(any)));
                    for k in &kinds {
                        lines.push(format!(
                            "{name} ({k} it){args} = {} it{args}",
                            spec_name(k, &m.name)
                        ));
                    }
                }
            }
            if lines.is_empty() {
                continue;
            }
            let _ = writeln!(
                s,
                "-- TODO: say what `{}` returns for each type that has it. The enum's follows from those.\n\
                 -- Uncomment once they have bodies:\n--",
                m.name
            );
            while lines.last().is_some_and(String::is_empty) {
                lines.pop();
            }
            for l in lines {
                let _ = writeln!(s, "{}", format!("-- {l}").trim_end());
            }
            s.push('\n');
        }
    }
    s
}

/// The name of the function that `rust_shim` makes.
pub const CALLEE: &str = "rattle_anything_call";

/// For a Rust original that takes trait objects: a module `shim` for the harness, a child of the
/// original's, which makes a `Box<dyn Shape>` of each value of the signature's `AnyShape` and
/// passes them on as the original wants them. None if it takes no trait objects.
pub fn rust_shim(sig: &Signature, function: &str, src: &str) -> Option<String> {
    let header = source::rust_fn_header(src, function)?;
    let header = crate::sig::expand_rust_aliases(src, &header);
    source::find_word(&header, "dyn", 0)?;
    let mut s = String::from("mod shim {\n    pub(super) use super::super::*;\n");
    let mut uses = String::new();
    for v in sig.vars().iter().filter(|v| is_any(&v.stands)) {
        let Ty::Enum { name, variants } = &v.stands else {
            continue;
        };
        let of = name.trim_start_matches("Any");
        // As the original writes it: `Box<dyn Shape + Send>`.
        let boxed = header
            .find("Box<dyn ")
            .into_iter()
            .chain(header.match_indices("Box<dyn ").map(|(i, _)| i))
            .filter_map(|i| Some(&header[i..=i + header[i..].find('>')?]))
            .find(|b| word_after(b, "dyn") == Some(of))
            .map_or_else(|| format!("Box<dyn {of}>"), String::from);
        let _ = writeln!(s, "    pub(super) type {name} = {boxed};");
        let _ = writeln!(
            s,
            "    #[allow(non_snake_case)]\n    pub(super) trait Make{of} {{"
        );
        for k in variants {
            let _ = writeln!(s, "        fn {0}(it: {0}) -> Self;", k.name);
        }
        let _ = writeln!(
            s,
            "    }}\n    #[allow(non_snake_case)]\n    impl Make{of} for {name} {{"
        );
        for k in variants {
            let _ = writeln!(
                s,
                "        fn {0}(it: {0}) -> Self {{\n            Box::new(it)\n        }}",
                k.name
            );
        }
        s.push_str("    }\n");
        let _ = writeln!(uses, "use shim::Make{of} as _;");
    }
    let open = header.find('(')?;
    let close = matching(&header, open)?;
    let mut params = Vec::new();
    let mut args = Vec::new();
    for (i, p) in split_top(&header[open + 1..close], ',')
        .iter()
        .filter(|p| !p.trim().is_empty())
        .enumerate()
    {
        let ty = p.split_once(':')?.1.trim();
        let object = ty.starts_with('&') && !ty.contains(['<', '[']);
        match source::find_word(ty, "dyn", 0).filter(|_| object) {
            Some(at) => {
                let of = word_after(&ty[at..], "dyn")?;
                params.push(format!("a{i}: &{}", any(of)));
                args.push(format!("&**a{i}"));
            }
            None => {
                params.push(format!("a{i}: {ty}"));
                args.push(format!("a{i}"));
            }
        }
    }
    let lifetimes = header[..open].find('<').map_or("", |at| &header[at..open]);
    let _ = writeln!(
        s,
        "    pub(super) fn {CALLEE}{lifetimes}({}){} {{\n        super::super::{function}({})\n    }}\n}}\n{uses}",
        params.join(", "),
        header[close + 1..].trim_end().trim_end_matches('{'),
        args.join(", ")
    );
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUST: &str = r#"
pub trait Shape {
    fn area(&self) -> u32;
    fn grown(&self, by: u8) -> u32 { self.area() + by as u32 }
}
pub struct Square { side: u8 }
struct Rect { w: u8, h: u8 }
struct Blob(Vec<u8>);
impl Shape for Square {
    fn area(&self) -> u32 { self.side as u32 * self.side as u32 }
}
impl Shape for Rect {
    fn area(&self) -> u32 { self.w as u32 * self.h as u32 }
    fn grown(&self, by: u8) -> u32 { by as u32 }
}
impl Shape for Blob { fn area(&self) -> u32 { 0 } }
fn total(shapes: &[Box<dyn Shape + Send>], one: &dyn Shape) -> u64 { 0 }
fn make() -> Box<dyn Shape> { todo!() }
fn over<S: Shape>(shapes: &[S]) -> u64 { 0 }
"#;

    fn infer(name: &str) -> Result<Signature> {
        Ok(crate::sig::infer("rust", RUST, name, &[])?.sig)
    }

    #[test]
    fn trait_objects_become_a_parameter() {
        let sig = infer("total").unwrap();
        assert_eq!(
            sig.to_string(),
            "fn total<S: Shape>(shapes: &[S], one: &S) -> u64"
        );
        assert_eq!(
            sig.struct_decls()[2..],
            [
                "enum AnyShape { Square(Square), Rect(Rect) }",
                "type S = AnyShape"
            ]
        );
        assert!(left_out(&sig, "rust", RUST)[0].contains("`Blob`"));
        assert!(format!("{:#}", infer("make").unwrap_err()).contains("as a result"));
        // A generic original takes one type at a time.
        assert_eq!(infer("over").unwrap().params[0].ty.to_string(), "&[Square]");
    }

    #[test]
    fn the_port_gets_the_trait_with_what_its_methods_return() {
        let mut sig = infer("total").unwrap();
        let env = crate::sig::parse_decls(&sig.struct_decls()).unwrap();
        let text = port_items(&sig, "rust", Some(RUST), &env, "#[total]", true, "");
        for part in [
            "    ghost area: { Self → ℕ };\n\n    fn area(&self) -> u32\n        ensures { result ≡ area self.now };",
            "    fn grown(&self, by: u8) -> u32 { self.area() + by as u32 }",
            "impl Shape for Square {\n    ghost area = { specs.square_area };\n\n    #[total]\n    fn area(&self)",
            "            AnyShape::Rect(it) => it.grown(by),",
        ] {
            assert!(text.contains(part), "{part}\n---\n{text}");
        }
        assert!(!text.contains("Blob"));
        learn(&mut sig, &text);
        assert_eq!(sig.members()[0].clause, "S-Shape.area");
        assert_eq!(sig.members()[0].ty, "S → ℕ");
        let specs = spec_todos(&sig, &text, "");
        assert!(
            specs.contains("-- abbrev pub rect_area : Rect-Type → ℕ\n"),
            "{specs}"
        );
        assert!(
            specs.contains("-- any_shape_area (Rect it) = rect_area it\n"),
            "{specs}"
        );
        let shim = rust_shim(&sig, "total", RUST).unwrap();
        assert!(
            shim.contains("type AnyShape = Box<dyn Shape + Send>;"),
            "{shim}"
        );
        assert!(shim.contains("super::super::total(a0, &**a1)"), "{shim}");
    }

    #[test]
    fn classes_of_other_languages_are_objects_too() {
        let py = "from abc import ABC, abstractmethod\nfrom dataclasses import dataclass\n\n\
                  class Shape(ABC):\n    @abstractmethod\n    def area(self) -> int: ...\n\n\
                  @dataclass\nclass Square(Shape):\n    side: int\n\n    def area(self) -> int:\n        return self.side ** 2\n\n\
                  @dataclass\nclass Rect(Shape):\n    w: int\n    h: int\n\n    def area(self) -> int:\n        return self.w * self.h\n\n\
                  def total(shapes: list[Shape], one: Shape) -> int:\n    return 0\n";
        let ts = "export interface Shape { area(): number; }\n\
                  export class Square implements Shape {\n  side: number;\n  constructor(side: number) { this.side = side; }\n  area(): number { return this.side * this.side; }\n}\n\
                  export function total(shapes: Shape[], one: Shape): number { return 0; }\n";
        for (lang, src) in [("python", py), ("typescript", ts)] {
            let sig = crate::sig::infer(lang, src, "total", &[]).unwrap().sig;
            assert!(
                sig.to_string()
                    .starts_with("fn total<S: Shape>(shapes: &[S], one: &S) -> "),
                "{sig}"
            );
            assert!(is_any(&sig.vars()[0].stands));
            let env = crate::sig::parse_decls(&sig.struct_decls()).unwrap();
            let text = port_items(&sig, lang, Some(src), &env, "", true, "");
            assert!(text.contains("ghost area: { Self → "), "{text}");
            assert!(text.contains("port Square.area from"), "{text}");
        }
    }

    #[test]
    fn type_parameters_of_other_languages() {
        let py = "from typing import TypeVar\nT = TypeVar(\"T\")\nN = TypeVar('N', int, float)\n\
                  def index_of(xs: list[T], y: T) -> int:\n    return 0\n\
                  def last[U](xs: list[U]) -> U | None:\n    return None\n\
                  def total(xs: list[N]) -> int:\n    return 0\n";
        let ts = "export function indexOf<T>(xs: T[], y: T): number { return 0; }\n\
                  export const last = <T,>(xs: T[]): T | null => null;\n";
        for (lang, src, name, is) in [
            (
                "python",
                py,
                "index_of",
                "fn index_of<T: PartialEq>(xs: &[T], y: &T) -> i64",
            ),
            (
                "python",
                py,
                "last",
                "fn last<U: PartialEq + Clone>(xs: &[U]) -> Option<U>",
            ),
            (
                "typescript",
                ts,
                "indexOf",
                "fn indexOf<T: PartialEq>(xs: &[T], y: &T) -> i64",
            ),
            (
                "typescript",
                ts,
                "last",
                "fn last<T: PartialEq + Clone>(xs: &[T]) -> Option<T>",
            ),
        ] {
            let sig = crate::sig::infer(lang, src, name, &[]).unwrap().sig;
            assert_eq!(sig.to_string(), is);
        }
        let e = crate::sig::infer("python", py, "total", &[]).err().unwrap();
        assert!(format!("{e:#}").contains("one of `int, float`"), "{e:#}");
    }
}
