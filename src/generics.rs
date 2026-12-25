//! Generic functions. A port of one is compiled and proved once, for every type that meets its
//! bounds. The original can only be run at a type, so a signature says what stands for each
//! parameter in the cases, `type T = u8`, and carries both forms: the concrete one, which the
//! wire format, the inputs and the originals go by, and the one with parameters, which the port
//! and its contract are written in.

use crate::sig::{Param, Signature, StructDecl, Ty, split_top};
use anyhow::{Context, Result, bail};

/// What stands for a parameter when nothing says. Its few values make equal ones common.
pub const STAND_IN: &str = "u8";

/// A type parameter: `T: PartialEq + Drop`.
#[derive(Clone, Debug, PartialEq)]
pub struct Var {
    pub name: String,
    pub bounds: Vec<String>,
    /// The type that stands for it in the cases.
    pub stands: Ty,
}

/// The form of a signature with its type parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct Generic {
    pub vars: Vec<Var>,
    pub params: Vec<Param>,
    pub ret: Ty,
    /// The ghost members of the port's own traits among the bounds (see `objects::learn`).
    pub traits: Vec<Member>,
}

/// What a bound gives contracts to speak of, as an argument of a spec.
#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    /// As a clause names it: `T-PartialEq.eq`.
    pub clause: String,
    pub ty: String,
    pub name: String,
}

/// Bounds of the standard library that plain values such as `u8` and `String` meet.
const KNOWN: &[&str] = &[
    "PartialEq",
    "Eq",
    "PartialOrd",
    "Ord",
    "Copy",
    "Clone",
    "ExactClone",
    "Debug",
    "Display",
    "ToString",
    "Default",
    "Hash",
    "Drop",
    "Send",
    "Sync",
    "Sized",
    "Unpin",
];

fn last_segment(bound: &str) -> &str {
    bound.rsplit("::").next().unwrap_or(bound).trim()
}

/// The end of `<..>` that opens at `open`, looking past `->`.
pub fn angle_end(s: &str, open: usize) -> Option<usize> {
    let b = s.as_bytes();
    let mut depth = 0i32;
    for i in open..b.len() {
        match b[i] {
            b'<' => depth += 1,
            b'>' if i > 0 && b[i - 1] == b'-' => {}
            b'>' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// Type parameters, each with its bounds.
pub type Bounded = Vec<(String, Vec<String>)>;

/// `name<T: Eq>(x: T) -> T where T: Drop` as `name(x: T) -> T` and its parameters with their
/// bounds. Lifetimes are left out.
pub fn split(text: &str) -> Result<(String, Bounded)> {
    let paren = text.find('(').unwrap_or(text.len());
    let mut vars: Bounded = Vec::new();
    let mut out = text.to_string();
    if let Some(open) = text[..paren].find('<') {
        let close = angle_end(text, open).context("unclosed `<` in the signature")?;
        for part in split_top(&text[open + 1..close].replace("->", "- "), ',') {
            let part = part.trim();
            if part.is_empty() || part.starts_with('\'') {
                continue;
            }
            if part.starts_with("const ") {
                bail!(
                    "`{part}` is a constant parameter, which can't be bridged: give a signature with a number in its place"
                );
            }
            let (name, bounds) = part.split_once(':').unwrap_or((part, ""));
            let name = name.trim().to_string();
            if !crate::sig::is_ident(&name) {
                bail!("`{name}` isn't a type parameter's name");
            }
            vars.push((name, bounds_of(bounds)?));
        }
        out = format!("{}{}", &text[..open], &text[close + 1..]);
    }
    if let Some((head, clause)) = out.clone().split_once(" where ") {
        out = head.to_string();
        let clause = clause.trim_end().trim_end_matches('{');
        for part in split_top(clause, ',') {
            let Some((name, bounds)) = part.split_once(':') else {
                continue;
            };
            let name = name.trim();
            if name.starts_with('\'') {
                continue;
            }
            let Some((_, all)) = vars.iter_mut().find(|(n, _)| n == name) else {
                bail!("the bound on `{name}` can't be bridged: only those on the type parameters");
            };
            for b in bounds_of(bounds)? {
                if !all.contains(&b) {
                    all.push(b);
                }
            }
        }
    }
    Ok((out, vars))
}

fn bounds_of(text: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for b in split_top(text, '+') {
        let b = b.trim();
        if b.is_empty() || b.starts_with('\'') {
            continue;
        }
        if b.starts_with('?') {
            bail!("`{b}` can't be bridged: Rattle has no values of a type without a size");
        }
        let name = last_segment(b.split('(').next().unwrap_or(b));
        if ["Fn", "FnMut", "FnOnce", "fn"].contains(&name) {
            bail!(
                "a function as an argument (`{b}`) can't be recorded: wrap the original in one that calls it with a function of its own"
            );
        }
        // The port names it without a path.
        let short = if b.contains('<') { b } else { name };
        if !out.iter().any(|o| o == short) {
            out.push(short.to_string());
        }
    }
    Ok(out)
}

/// The declarations with one for each parameter that has none: `type T = u8`.
pub fn stand_ins(vars: &[(String, Vec<String>)], env: &[StructDecl]) -> Result<Vec<StructDecl>> {
    let mut env = env.to_vec();
    for (name, bounds) in vars {
        if env.iter().any(|d| d.name == *name && d.alias.is_some()) {
            continue;
        }
        if let Some(b) = bounds.iter().find(|b| !KNOWN.contains(&b.as_str())) {
            bail!(
                "say which type stands for `{name}` in the recorded cases, one that is `{b}`: --types \"type {name} = ..\""
            );
        }
        // Before a struct of the same name, which the parameter hides.
        env.insert(0, StructDecl::alias(name, STAND_IN));
    }
    Ok(env)
}

impl Ty {
    /// The type with what stands for each parameter in its place.
    pub fn concrete(&self) -> Ty {
        let sub = |t: &Ty| Box::new(t.concrete());
        match self {
            Ty::Var { stands, .. } => stands.concrete(),
            Ty::List {
                elem,
                borrowed,
                vec_ref,
            } => Ty::List {
                elem: sub(elem),
                borrowed: *borrowed,
                vec_ref: *vec_ref,
            },
            Ty::Array { elem, len } => Ty::Array {
                elem: sub(elem),
                len: *len,
            },
            Ty::Option(t) => Ty::Option(sub(t)),
            Ty::Result(a, b) => Ty::Result(sub(a), sub(b)),
            Ty::Tuple(ts) => Ty::Tuple(ts.iter().map(Ty::concrete).collect()),
            Ty::Ref(t) => Ty::Ref(sub(t)),
            t => t.clone(),
        }
    }

    /// Whether the type holds a `var` that isn't behind a reference.
    fn owns(&self, var: &str) -> bool {
        match self {
            Ty::Var { name, .. } => name == var,
            // Of a `&mut` parameter too, whose old value an assignment drops.
            t if t.is_borrowed() => false,
            Ty::List { elem, .. } | Ty::Array { elem, .. } => elem.owns(var),
            Ty::Option(t) => t.owns(var),
            Ty::Result(a, b) => a.owns(var) || b.owns(var),
            Ty::Tuple(ts) => ts.iter().any(|t| t.owns(var)),
            _ => false,
        }
    }
}

fn nested_option(t: &Ty) -> bool {
    match t {
        Ty::Option(t) => matches!(**t, Ty::Option(_)) || nested_option(t),
        Ty::List { elem, .. } | Ty::Array { elem, .. } => nested_option(elem),
        Ty::Result(a, b) => nested_option(a) || nested_option(b),
        Ty::Tuple(ts) => ts.iter().any(nested_option),
        Ty::Ref(t) => nested_option(t),
        _ => false,
    }
}

/// `sig`, parsed with its parameters in place, as a signature with both forms.
pub fn both_forms(mut sig: Signature, vars: Bounded, env: &[StructDecl]) -> Result<Signature> {
    if !vars.is_empty() {
        let vars = vars
            .into_iter()
            .map(|(name, bounds)| {
                let stands = crate::sig::parse_ty_in(&name, env)
                    .with_context(|| format!("in the type that stands for `{name}`"))?
                    .concrete();
                if stands.is_borrowed() {
                    bail!("a borrowed type can't stand for `{name}`: give an owned one");
                }
                Ok(Var {
                    name,
                    bounds,
                    stands,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        sig.generic = Some(Box::new(Generic {
            vars,
            params: sig.params.clone(),
            ret: sig.ret.clone(),
            traits: Vec::new(),
        }));
    }
    for p in &mut sig.params {
        p.ty = p.ty.concrete();
    }
    sig.ret = sig.ret.concrete();
    if sig
        .params
        .iter()
        .map(|p| &p.ty)
        .chain([&sig.ret])
        .any(nested_option)
    {
        bail!("nested Option can't be bridged: let another type stand for the parameter");
    }
    Ok(sig)
}

impl Signature {
    /// The parameters as the port has them, which may name type parameters.
    pub fn port_params(&self) -> &[Param] {
        self.generic.as_ref().map_or(&self.params, |g| &g.params)
    }

    /// The return type as the port has it.
    pub fn port_ret(&self) -> &Ty {
        self.generic.as_ref().map_or(&self.ret, |g| &g.ret)
    }

    /// The type parameters.
    pub fn vars(&self) -> &[Var] {
        self.generic.as_ref().map_or(&[], |g| &g.vars)
    }

    /// `<T: PartialEq>`, or nothing.
    pub fn angle(&self) -> String {
        let vars: Vec<String> = self
            .vars()
            .iter()
            .map(|v| {
                if v.bounds.is_empty() {
                    v.name.clone()
                } else {
                    format!("{}: {}", v.name, v.bounds.join(" + "))
                }
            })
            .collect();
        if vars.is_empty() {
            String::new()
        } else {
            format!("<{}>", vars.join(", "))
        }
    }

    /// `::<u8>`, for a call at the types that stand for the parameters, or nothing.
    pub fn turbofish(&self, prefix: &str) -> String {
        let tys: Vec<String> = self.vars().iter().map(|v| v.stands.rust(prefix)).collect();
        if tys.is_empty() {
            String::new()
        } else {
            format!("::<{}>", tys.join(", "))
        }
    }

    /// The signature with the bounds that Rattle needs. A value of a type parameter can't go out
    /// of scope without `Drop`, and a clone or an owned value has to. A `Clone` says nothing about
    /// the clone, and `ExactClone` beside it that they are equal, which a spec wants.
    pub fn with_rattle_bounds(mut self, exact: bool) -> Signature {
        let Some(g) = &mut self.generic else {
            return self;
        };
        for v in &mut g.vars {
            let has = |b: &str| v.bounds.iter().any(|x| x == b);
            let owned = g.params.iter().any(|p| p.ty.owns(&v.name))
                || g.ret.owns(&v.name)
                || has("Clone")
                || has("ExactClone")
                || has("Default");
            if exact && has("Clone") && !has("Copy") && !has("ExactClone") {
                v.bounds.push("ExactClone".into());
            }
            let has = |b: &str| v.bounds.iter().any(|x| x == b);
            if owned && !has("Copy") && !has("Drop") {
                v.bounds.push("Drop".into());
            }
        }
        self
    }

    /// What the bounds give a contract to speak of: how two values compare.
    pub fn members(&self) -> Vec<Member> {
        let mut out = self.generic.as_ref().map_or(vec![], |g| g.traits.clone());
        for v in self.vars() {
            let t = &v.name;
            let has = |b: &str| v.bounds.iter().any(|x| x == b);
            let mut add = |clause: String, ty: String, name: &str| {
                let name = if self.vars().len() > 1 {
                    format!("{name}_{}", t.to_lowercase())
                } else {
                    name.to_string()
                };
                out.push(Member { clause, ty, name });
            };
            if has("Ord") {
                add(
                    format!("{t}-Ord.cmp"),
                    format!("{t} → {t} → Ordering"),
                    "cmp",
                );
            } else if has("PartialOrd") {
                add(
                    format!("{t}-PartialOrd.partial_cmp"),
                    format!("{t} → {t} → Option Ordering"),
                    "partial_cmp",
                );
            }
            if has("PartialEq") || (has("Eq") && !has("Ord")) {
                add(
                    format!("{t}-PartialEq.eq"),
                    format!("{t} → {t} → Bool"),
                    "eq",
                );
            }
        }
        out
    }

    /// With `Clone` for each type parameter of which the result has a value. Other languages hand
    /// out what they were given with no word of it.
    pub fn with_clones(mut self) -> Signature {
        if let Some(g) = &mut self.generic {
            let ret = g.ret.clone();
            for v in &mut g.vars {
                let has = v.bounds.iter().any(|b| b == "Clone" || b == "Copy");
                if ret.owns(&v.name) && !has {
                    v.bounds.push("Clone".into());
                }
            }
        }
        self
    }

    /// How the cases and the proof differ in what they cover, for a report.
    pub fn stand_in_note(&self) -> Option<String> {
        if self.vars().is_empty() {
            return None;
        }
        let stands: Vec<String> = self
            .vars()
            .iter()
            .map(|v| match &v.stands {
                Ty::Enum { variants, .. } if crate::objects::is_any(&v.stands) => {
                    let each: Vec<String> =
                        variants.iter().map(|k| format!("`{}`", k.name)).collect();
                    let each = each.join(" or ");
                    format!("`{}` is `{}`, which is {each}", v.name, v.stands)
                }
                _ => format!("`{}` is `{}`", v.name, v.stands),
            })
            .collect();
        let every: Vec<String> = self
            .vars()
            .iter()
            .map(|v| {
                // Rattle's own marks say nothing of what the type is.
                let marks = ["Drop", "ExactClone"];
                let bounds = v.bounds.iter().filter(|b| !marks.contains(&b.as_str()));
                let bounds: Vec<&str> = bounds.map(String::as_str).collect();
                if bounds.is_empty() {
                    format!("every `{}`", v.name)
                } else {
                    format!("every `{}: {}`", v.name, bounds.join(" + "))
                }
            })
            .collect();
        Some(format!(
            "in the recorded cases {}; a proof is for {}",
            stands.join(" and "),
            every.join(" and ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sig::parse_decls;

    fn parse(s: &str, types: &[&str]) -> Result<Signature> {
        let types: Vec<String> = types.iter().map(|t| t.to_string()).collect();
        Signature::parse_with(s, &parse_decls(&types).unwrap())
    }

    #[test]
    fn a_generic_signature_has_both_forms() {
        let s = parse(
            "fn position<T: PartialEq>(xs: &[T], y: &T) -> Option<usize>",
            &[],
        )
        .unwrap();
        assert_eq!(
            s.to_string(),
            "fn position<T: PartialEq>(xs: &[T], y: &T) -> Option<usize>"
        );
        assert_eq!(s.params[0].ty.to_string(), "&[u8]");
        assert_eq!(s.params[1].ty.to_string(), "&u8");
        assert_eq!(s.struct_decls(), ["type T = u8"]);
        assert_eq!(s.turbofish("port"), "::<u8>");
        assert_eq!(s.members()[0].clause, "T-PartialEq.eq");
        let again = parse(&s.to_string(), &["type T = u8"]).unwrap();
        assert_eq!(again, s);
    }

    #[test]
    fn a_type_stands_for_a_parameter() {
        let s = parse(
            "pub fn pick<'a, K, V>(m: &'a [(K, V)], k: &K) -> Option<V> where K: std::cmp::Ord, V: Clone {",
            &["type K = String", "type V = P", "struct P { x: i8, y: i8 }"],
        )
        .unwrap()
        .with_rattle_bounds(true);
        assert_eq!(
            s.to_string(),
            "fn pick<K: Ord, V: Clone + ExactClone + Drop>(m: &[(K, V)], k: &K) -> Option<V>"
        );
        assert_eq!(
            s.params[1].ty,
            Ty::Ref(Box::new(Ty::Str { borrowed: false }))
        );
        assert_eq!(s.ret.to_string(), "Option<P>");
        assert_eq!(
            s.struct_decls(),
            ["struct P { x: i8, y: i8 }", "type K = String", "type V = P"]
        );
        assert_eq!(s.members()[0].name, "cmp_k");
    }

    #[test]
    fn what_cant_be_bridged_says_so() {
        for (s, why) in [
            (
                "fn f<F: Fn(u8) -> u8>(f: F) -> u8",
                "a function as an argument",
            ),
            (
                "fn f<const N: usize>(x: [u8; N]) -> u8",
                "constant parameter",
            ),
            ("fn f<S: Shape>(x: &S) -> u8", "which type stands for `S`"),
            ("fn f<T: ?Sized>(x: &T) -> u8", "without a size"),
        ] {
            let e = format!("{:#}", parse(s, &[]).unwrap_err());
            assert!(e.contains(why), "{s}: {e}");
        }
        let e = parse("fn f<T>(x: Option<T>) -> u8", &["type T = Option<u8>"]).unwrap_err();
        assert!(format!("{e:#}").contains("nested Option"));
    }
}
