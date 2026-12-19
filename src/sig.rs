//! Signatures in Rattle (Rust) syntax: `fn clamp(x: i64, lo: i64, hi: i64) -> i64`.
//!
//! The canonical form of a unit's interface is always a Rattle signature, whatever the
//! original's language. Each type here has a wire encoding, an input generator and a view in
//! contracts (`ℕ`, `ℤ`, `Bool`, `List ℕ`...).

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntKind {
    U8,
    U16,
    U32,
    U64,
    Usize,
    I8,
    I16,
    I32,
    I64,
    Isize,
}

impl IntKind {
    pub fn parse(s: &str) -> Option<IntKind> {
        Some(match s {
            "u8" => IntKind::U8,
            "u16" => IntKind::U16,
            "u32" => IntKind::U32,
            "u64" => IntKind::U64,
            "usize" => IntKind::Usize,
            "i8" => IntKind::I8,
            "i16" => IntKind::I16,
            "i32" => IntKind::I32,
            "i64" => IntKind::I64,
            "isize" => IntKind::Isize,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            IntKind::U8 => "u8",
            IntKind::U16 => "u16",
            IntKind::U32 => "u32",
            IntKind::U64 => "u64",
            IntKind::Usize => "usize",
            IntKind::I8 => "i8",
            IntKind::I16 => "i16",
            IntKind::I32 => "i32",
            IntKind::I64 => "i64",
            IntKind::Isize => "isize",
        }
    }

    pub fn signed(self) -> bool {
        matches!(
            self,
            IntKind::I8 | IntKind::I16 | IntKind::I32 | IntKind::I64 | IntKind::Isize
        )
    }

    /// `usize` and `isize` are taken as 64-bit: scaffolds pin `#![targets("x86_64-linux")]`.
    pub fn min(self) -> i128 {
        match self {
            IntKind::U8 | IntKind::U16 | IntKind::U32 | IntKind::U64 | IntKind::Usize => 0,
            IntKind::I8 => i8::MIN as i128,
            IntKind::I16 => i16::MIN as i128,
            IntKind::I32 => i32::MIN as i128,
            IntKind::I64 | IntKind::Isize => i64::MIN as i128,
        }
    }

    pub fn max(self) -> i128 {
        match self {
            IntKind::U8 => u8::MAX as i128,
            IntKind::U16 => u16::MAX as i128,
            IntKind::U32 => u32::MAX as i128,
            IntKind::U64 | IntKind::Usize => u64::MAX as i128,
            IntKind::I8 => i8::MAX as i128,
            IntKind::I16 => i16::MAX as i128,
            IntKind::I32 => i32::MAX as i128,
            IntKind::I64 | IntKind::Isize => i64::MAX as i128,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ty {
    Int(IntKind),
    Bool,
    F64,
    /// `String` when owned, `&str` when borrowed.
    Str {
        borrowed: bool,
    },
    /// `Vec<T>` when owned; `&[T]` (or `&Vec<T>`, kept as written) when borrowed.
    List {
        elem: Box<Ty>,
        borrowed: bool,
        vec_ref: bool,
    },
    Option(Box<Ty>),
    Unit,
}

impl Ty {
    pub fn is_borrowed(&self) -> bool {
        matches!(
            self,
            Ty::Str { borrowed: true } | Ty::List { borrowed: true, .. }
        )
    }

    /// The owned type that holds a value of this type in a harness.
    pub fn owned(&self) -> Ty {
        match self {
            Ty::Str { .. } => Ty::Str { borrowed: false },
            Ty::List { elem, .. } => Ty::List {
                elem: Box::new(elem.owned()),
                borrowed: false,
                vec_ref: false,
            },
            Ty::Option(t) => Ty::Option(Box::new(t.owned())),
            t => t.clone(),
        }
    }

    /// A short, unique name for generated helper functions.
    pub fn mangle(&self) -> String {
        match self {
            Ty::Int(k) => k.name().to_string(),
            Ty::Bool => "bool".into(),
            Ty::F64 => "f64".into(),
            Ty::Str { .. } => "str".into(),
            Ty::List { elem, .. } => format!("list_{}", elem.mangle()),
            Ty::Option(t) => format!("opt_{}", t.mangle()),
            Ty::Unit => "unit".into(),
        }
    }

    /// How contracts see the type (see the `rattle` skill's table "How clauses see values").
    pub fn antt(&self) -> String {
        match self {
            Ty::Int(k) if k.signed() => "ℤ".into(),
            Ty::Int(_) => "ℕ".into(),
            Ty::Bool => "Bool".into(),
            Ty::F64 => "Float".into(),
            Ty::Str { .. } => "List ℕ".into(),
            Ty::List { elem, .. } => format!("List {}", paren(&elem.antt())),
            Ty::Option(t) => format!("Option {}", paren(&t.antt())),
            Ty::Unit => "⊤".into(),
        }
    }

    /// A descriptor that the generated harnesses for Python and Node read.
    pub fn descriptor(&self) -> Value {
        match self {
            Ty::Int(k) => {
                json!({"k": "int", "name": k.name(), "min": k.min().to_string(), "max": k.max().to_string()})
            }
            Ty::Bool => json!({"k": "bool"}),
            Ty::F64 => json!({"k": "f64"}),
            Ty::Str { .. } => json!({"k": "str"}),
            Ty::List { elem, .. } => json!({"k": "list", "elem": elem.descriptor()}),
            Ty::Option(t) => json!({"k": "opt", "inner": t.descriptor()}),
            Ty::Unit => json!({"k": "unit"}),
        }
    }

    pub fn contains_f64(&self) -> bool {
        match self {
            Ty::F64 => true,
            Ty::List { elem, .. } => elem.contains_f64(),
            Ty::Option(t) => t.contains_f64(),
            _ => false,
        }
    }
}

fn paren(s: &str) -> String {
    if s.contains(' ') {
        format!("({s})")
    } else {
        s.to_string()
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ty::Int(k) => write!(f, "{}", k.name()),
            Ty::Bool => write!(f, "bool"),
            Ty::F64 => write!(f, "f64"),
            Ty::Str { borrowed: true } => write!(f, "&str"),
            Ty::Str { borrowed: false } => write!(f, "String"),
            Ty::List {
                elem,
                borrowed: true,
                vec_ref: true,
            } => write!(f, "&Vec<{elem}>"),
            Ty::List {
                elem,
                borrowed: true,
                vec_ref: false,
            } => write!(f, "&[{elem}]"),
            Ty::List { elem, .. } => write!(f, "Vec<{elem}>"),
            Ty::Option(t) => write!(f, "Option<{t}>"),
            Ty::Unit => write!(f, "()"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub name: String,
    pub ty: Ty,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Signature {
    pub name: String,
    pub params: Vec<Param>,
    pub ret: Ty,
}

impl fmt::Display for Signature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "fn {}(", self.name)?;
        for (i, p) in self.params.iter().enumerate() {
            if i > 0 {
                write!(f, ", ")?;
            }
            write!(f, "{}: {}", p.name, p.ty)?;
        }
        write!(f, ")")?;
        if self.ret != Ty::Unit {
            write!(f, " -> {}", self.ret)?;
        }
        Ok(())
    }
}

impl Signature {
    pub fn parse(text: &str) -> Result<Signature> {
        let t = text.trim();
        let t = t.strip_prefix("pub ").unwrap_or(t).trim_start();
        let t = t
            .strip_prefix("fn ")
            .with_context(|| format!("a signature starts with `fn`: {text}"))?;
        let open = t.find('(').context("missing `(` in signature")?;
        let name = t[..open].trim().to_string();
        if name.contains('<') {
            bail!("generic functions can't be bridged yet: give a concrete signature with --sig");
        }
        if !is_ident(&name) {
            bail!("`{name}` is not a function name");
        }
        let close = matching(t, open).context("missing `)` in signature")?;
        let params_text = &t[open + 1..close];
        let mut params = Vec::new();
        for part in split_top(params_text, ',') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let colon = part
                .find(':')
                .with_context(|| format!("parameter `{part}` has no type"))?;
            let pname = part[..colon].trim().trim_start_matches("mut ").trim();
            if pname == "self" || pname.ends_with("self") {
                bail!("methods can't be bridged yet: wrap `{name}` in a free function");
            }
            let ty = parse_ty(part[colon + 1..].trim())
                .with_context(|| format!("in parameter `{pname}`"))?;
            if let Ty::List { elem, .. } = &ty
                && elem.is_borrowed()
            {
                bail!("a list of borrowed values (`{ty}`) can't be bridged; use Vec<String>");
            }
            params.push(Param {
                name: pname.to_string(),
                ty,
            });
        }
        let rest = t[close + 1..].trim();
        let rest = rest.split(" where ").next().unwrap_or(rest);
        let rest = rest
            .trim_end_matches('{')
            .trim()
            .trim_end_matches(';')
            .trim();
        let ret = if let Some(r) = rest.strip_prefix("->") {
            // Stop at a contract clause, if a whole Rattle header was given.
            let r = cut_at_clause(r);
            parse_ty(r.trim()).context("in the return type")?
        } else {
            Ty::Unit
        };
        if ret.is_borrowed() {
            bail!("a borrowed return type (`{ret}`) can't be bridged; return an owned value");
        }
        Ok(Signature { name, params, ret })
    }

    /// The arguments as a clause names them: `x`, `xs.now` for a `&`.
    pub fn clause_args(&self) -> Vec<String> {
        self.params
            .iter()
            .map(|p| {
                if p.ty.is_borrowed() {
                    format!("{}.now", p.name)
                } else {
                    p.name.clone()
                }
            })
            .collect()
    }

    pub fn contains_f64(&self) -> bool {
        self.ret.contains_f64() || self.params.iter().any(|p| p.ty.contains_f64())
    }
}

fn cut_at_clause(r: &str) -> &str {
    let mut end = r.len();
    for kw in [
        " requires",
        " ensures",
        " always",
        " panics_only_if",
        "\nrequires",
        "\nensures",
    ] {
        if let Some(i) = r.find(kw) {
            end = end.min(i);
        }
    }
    &r[..end]
}

pub fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c == '_' || c.is_ascii_alphabetic() => {}
        _ => return false,
    }
    chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
}

fn matching(s: &str, open: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let (o, c) = (bytes[open], close_of(bytes[open]));
    let mut depth = 0i32;
    for (i, &b) in bytes.iter().enumerate().skip(open) {
        if b == o {
            depth += 1;
        } else if b == c {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn close_of(b: u8) -> u8 {
    match b {
        b'(' => b')',
        b'[' => b']',
        b'{' => b'}',
        b'<' => b'>',
        _ => b,
    }
}

/// Splits on `sep` outside of brackets.
pub fn split_top(s: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    for c in s.chars() {
        match c {
            '(' | '[' | '<' | '{' => depth += 1,
            ')' | ']' | '>' | '}' => depth -= 1,
            _ => {}
        }
        if c == sep && depth == 0 {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    out.push(cur);
    out
}

pub fn parse_ty(s: &str) -> Result<Ty> {
    let s = s.trim();
    // Drop lifetimes: `&'a str` → `&str`.
    let s = strip_lifetimes(s);
    let s = s.as_str();
    if s == "()" || s.is_empty() {
        return Ok(Ty::Unit);
    }
    if let Some(k) = IntKind::parse(s) {
        return Ok(Ty::Int(k));
    }
    match s {
        "bool" => return Ok(Ty::Bool),
        "f64" => return Ok(Ty::F64),
        "String" => return Ok(Ty::Str { borrowed: false }),
        "&str" | "&String" => return Ok(Ty::Str { borrowed: true }),
        "f32" => bail!("f32 isn't supported by the wire format yet; use f64"),
        "char" => bail!("char isn't supported by the wire format yet; use u32 or String"),
        _ => {}
    }
    if let Some(inner) = s.strip_prefix("&mut ") {
        bail!("`&mut {inner}` parameters can't be bridged yet: return the new value instead");
    }
    if let Some(inner) = s.strip_prefix("&[").and_then(|r| r.strip_suffix(']')) {
        return Ok(Ty::List {
            elem: Box::new(parse_ty(inner)?),
            borrowed: true,
            vec_ref: false,
        });
    }
    if let Some(inner) = s.strip_prefix("&Vec<").and_then(|r| r.strip_suffix('>')) {
        return Ok(Ty::List {
            elem: Box::new(parse_ty(inner)?),
            borrowed: true,
            vec_ref: true,
        });
    }
    if let Some(inner) = s.strip_prefix("Vec<").and_then(|r| r.strip_suffix('>')) {
        return Ok(Ty::List {
            elem: Box::new(parse_ty(inner)?),
            borrowed: false,
            vec_ref: false,
        });
    }
    if let Some(inner) = s.strip_prefix("Option<").and_then(|r| r.strip_suffix('>')) {
        let t = parse_ty(inner)?;
        if matches!(t, Ty::Option(_)) {
            bail!("nested Option can't be bridged");
        }
        if t.is_borrowed() {
            bail!("Option of a borrowed value can't be bridged; use Option<String>");
        }
        return Ok(Ty::Option(Box::new(t)));
    }
    bail!(
        "type `{s}` isn't supported by the wire format. Supported: integers, bool, f64, String/&str, Vec<T>/&[T], Option<T>, ()"
    )
}

fn strip_lifetimes(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\'' {
            while let Some(&n) = chars.peek() {
                if n == '_' || n.is_ascii_alphanumeric() {
                    chars.next();
                } else {
                    break;
                }
            }
            while chars.peek() == Some(&' ') {
                chars.next();
            }
            continue;
        }
        out.push(c);
    }
    out.replace("& ", "&")
}

/// Infers a signature from the original's source, for the languages that carry types.
pub fn infer(lang: &str, source: &str, function: &str) -> Result<Signature> {
    match lang {
        "rust" => infer_rust(source, function),
        "python" => infer_python(source, function),
        "typescript" | "javascript" => infer_ts(source, function),
        other => {
            bail!("can't infer a signature from {other}: pass --sig \"fn {function}(..) -> ..\"")
        }
    }
}

fn infer_rust(source: &str, function: &str) -> Result<Signature> {
    let header = crate::source::rust_fn_header(source, function)
        .with_context(|| format!("no `fn {function}` in the Rust source"))?;
    Signature::parse(&header)
}

fn infer_python(source: &str, function: &str) -> Result<Signature> {
    let needle = format!("def {function}(");
    let start = source
        .find(&needle)
        .with_context(|| format!("no `def {function}(` in the Python source"))?;
    let open = start + needle.len() - 1;
    let close = matching(source, open).context("unclosed `(` in the def")?;
    let params_text = &source[open + 1..close];
    let after = &source[close + 1..];
    let colon = after.find(':').context("missing `:` after the def")?;
    let ret_text = after[..colon].trim();
    let mut params = Vec::new();
    for part in split_top(params_text, ',') {
        let part = part.trim();
        if part.is_empty() || part == "/" || part == "*" {
            continue;
        }
        let part = part.split('=').next().unwrap().trim();
        let Some((pname, ann)) = part.split_once(':') else {
            bail!(
                "parameter `{part}` of `{function}` has no type hint: add one, or pass --sig \"fn {function}(..) -> ..\""
            );
        };
        params.push(Param {
            name: pname.trim().to_string(),
            ty: py_ty(ann.trim(), true)?,
        });
    }
    let ret = match ret_text.strip_prefix("->") {
        Some(r) => py_ty(r.trim(), false)?,
        None => bail!("`{function}` has no return annotation: add one, or pass --sig"),
    };
    Ok(Signature {
        name: function.to_string(),
        params,
        ret,
    })
}

fn py_ty(ann: &str, arg: bool) -> Result<Ty> {
    let a = ann.replace(' ', "");
    if let Some(inner) = a
        .strip_prefix("Optional[")
        .and_then(|r| r.strip_suffix(']'))
    {
        return Ok(Ty::Option(Box::new(py_ty(inner, false)?)));
    }
    if let Some(inner) = a.strip_suffix("|None").or_else(|| a.strip_prefix("None|")) {
        return Ok(Ty::Option(Box::new(py_ty(inner, false)?)));
    }
    for prefix in ["list[", "List[", "Sequence[", "tuple[", "Tuple["] {
        if let Some(inner) = a.strip_prefix(prefix).and_then(|r| r.strip_suffix(']')) {
            let inner = inner.trim_end_matches(",...");
            return Ok(Ty::List {
                elem: Box::new(py_ty(inner, false)?),
                borrowed: arg,
                vec_ref: false,
            });
        }
    }
    Ok(match a.as_str() {
        "int" => Ty::Int(IntKind::I64),
        "bool" => Ty::Bool,
        "float" => Ty::F64,
        "str" => Ty::Str { borrowed: arg },
        "None" => Ty::Unit,
        other => bail!("Python type `{other}` has no default mapping; pass --sig"),
    })
}

fn infer_ts(source: &str, function: &str) -> Result<Signature> {
    let candidates = [
        format!("function {function}("),
        format!("function {function} ("),
    ];
    let (start, needle) = candidates
        .iter()
        .find_map(|n| source.find(n.as_str()).map(|i| (i, n.clone())))
        .or_else(|| {
            // `const f = (a: number): number =>`
            let n = format!("{function} = (");
            source.find(&n).map(|i| (i, n))
        })
        .with_context(|| format!("no `function {function}(` in the source"))?;
    let open = start + needle.len() - 1;
    let close = matching(source, open).context("unclosed `(`")?;
    let mut params = Vec::new();
    for part in split_top(&source[open + 1..close], ',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let part = part.split('=').next().unwrap().trim();
        let Some((pname, ann)) = part.split_once(':') else {
            bail!("parameter `{part}` has no type: pass --sig \"fn {function}(..) -> ..\"");
        };
        let optional = pname.trim().ends_with('?');
        let mut ty = ts_ty(ann.trim(), true, true)?;
        if optional {
            ty = Ty::Option(Box::new(ty.owned()));
        }
        params.push(Param {
            name: pname.trim().trim_end_matches('?').to_string(),
            ty,
        });
    }
    let after = source[close + 1..].trim_start();
    let ret = match after.strip_prefix(':') {
        Some(r) => {
            let end = r.find(['{', '=']).unwrap_or(r.len());
            ts_ty(r[..end].trim(), false, false)?
        }
        None => bail!("`{function}` has no return type: add one, or pass --sig"),
    };
    Ok(Signature {
        name: function.to_string(),
        params,
        ret,
    })
}

/// `arg`: a borrowed parameter. `narrow`: an input, where a JS number maps to `i32`, since
/// every `i32` is exact as a double and bitwise operators work on 32 bits.
fn ts_ty(ann: &str, arg: bool, narrow: bool) -> Result<Ty> {
    let a = ann.replace(' ', "");
    for suffix in ["|null", "|undefined"] {
        if let Some(inner) = a.strip_suffix(suffix) {
            return Ok(Ty::Option(Box::new(ts_ty(inner, false, narrow)?)));
        }
    }
    if let Some(inner) = a.strip_suffix("[]") {
        return Ok(Ty::List {
            elem: Box::new(ts_ty(inner, false, narrow)?),
            borrowed: arg,
            vec_ref: false,
        });
    }
    if let Some(inner) = a
        .strip_prefix("Array<")
        .or_else(|| a.strip_prefix("ReadonlyArray<"))
        .and_then(|r| r.strip_suffix('>'))
    {
        return Ok(Ty::List {
            elem: Box::new(ts_ty(inner, false, narrow)?),
            borrowed: arg,
            vec_ref: false,
        });
    }
    Ok(match a.as_str() {
        // A JS number is a double. Integers are the common case for ports; --sig says otherwise.
        "number" if narrow => Ty::Int(IntKind::I32),
        "number" => Ty::Int(IntKind::I64),
        "bigint" => Ty::Int(IntKind::I64),
        "boolean" => Ty::Bool,
        "string" => Ty::Str { borrowed: arg },
        "void" | "undefined" => Ty::Unit,
        other => bail!("TypeScript type `{other}` has no default mapping; pass --sig"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rattle_signatures() {
        let s = Signature::parse("pub fn find(items: &[u32], key: u32) -> Option<usize>").unwrap();
        assert_eq!(s.name, "find");
        assert_eq!(s.params.len(), 2);
        assert!(s.params[0].ty.is_borrowed());
        assert_eq!(s.ret, Ty::Option(Box::new(Ty::Int(IntKind::Usize))));
        assert_eq!(
            s.to_string(),
            "fn find(items: &[u32], key: u32) -> Option<usize>"
        );
        assert_eq!(s.clause_args(), vec!["items.now", "key"]);
    }

    #[test]
    fn stops_at_clauses_and_lifetimes() {
        let s =
            Signature::parse("fn max<>(x: u8, y: u8) -> u8 ensures { result ≡ specs.larger x y }");
        assert!(s.is_err()); // generics
        let s = Signature::parse("fn first<'a>(x: &'a str) -> String");
        assert!(s.is_err());
        let s = Signature::parse(
            "fn max(x: u8, y: u8) -> u8\n    ensures { result ≡ specs.larger x y }",
        )
        .unwrap();
        assert_eq!(s.ret, Ty::Int(IntKind::U8));
        let s = Signature::parse("fn first(x: &'a str) -> String").unwrap();
        assert_eq!(s.params[0].ty, Ty::Str { borrowed: true });
    }

    #[test]
    fn infers_python() {
        let src = "def clamp(x: int, lo: int, hi: int) -> int:\n    return max(lo, min(x, hi))\n";
        let s = infer("python", src, "clamp").unwrap();
        assert_eq!(s.to_string(), "fn clamp(x: i64, lo: i64, hi: i64) -> i64");
        let src = "def pick(xs: list[int], k: str | None = None) -> Optional[str]:\n    pass\n";
        let s = infer("python", src, "pick").unwrap();
        assert_eq!(
            s.to_string(),
            "fn pick(xs: &[i64], k: Option<String>) -> Option<String>"
        );
    }

    #[test]
    fn infers_typescript() {
        let src = "export function hasAt(text: string): boolean { return text.includes('@'); }";
        let s = infer("typescript", src, "hasAt").unwrap();
        assert_eq!(s.to_string(), "fn hasAt(text: &str) -> bool");
    }

    #[test]
    fn antt_views() {
        assert_eq!(parse_ty("&[u32]").unwrap().antt(), "List ℕ");
        assert_eq!(parse_ty("Option<i32>").unwrap().antt(), "Option ℤ");
        assert_eq!(parse_ty("Vec<Vec<u8>>").unwrap().antt(), "List (List ℕ)");
    }
}
