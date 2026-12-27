//! Signatures in Rattle (Rust) syntax: `fn clamp(x: i64, lo: i64, hi: i64) -> i64`.
//!
//! The canonical form of a unit's interface is always a Rattle signature, whatever the
//! original's language. Each type here has a wire encoding, an input generator and a view in
//! contracts (`ℕ`, `ℤ`, `Bool`, `List ℕ`, `ℕ × Bool`...).
//!
//! Structs are plain data: a name and named fields, declared in Rust syntax
//! (`struct Point { x: i32, y: i32 }`). They come from the original's source (Rust structs,
//! Python dataclasses, TypeScript interfaces) or from `--types`, and a project keeps their
//! declarations in its manifest.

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

/// The longest array that a harness decodes. Its decoder is unrolled, element by element.
pub const MAX_ARRAY: usize = 64;

#[derive(Clone, Debug, PartialEq)]
pub enum Ty {
    Int(IntKind),
    Bool,
    F64,
    Char,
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
    /// `[T; N]`.
    Array {
        elem: Box<Ty>,
        len: usize,
    },
    Option(Box<Ty>),
    Result(Box<Ty>, Box<Ty>),
    /// `(A, B, ...)`, with at least two elements.
    Tuple(Vec<Ty>),
    Struct {
        name: String,
        fields: Vec<(String, Ty)>,
    },
    /// An enum of unit, tuple and struct variants.
    Enum {
        name: String,
        variants: Vec<Variant>,
    },
    /// `&T` for a type that isn't a string or a slice: `&Point`, `&(u8, u8)`, `&[u8; 4]`.
    Ref(Box<Ty>),
    /// A type parameter, with the type that stands for it in the cases. Only a signature's
    /// generic form has these (see `generics.rs`).
    Var {
        name: String,
        stands: Box<Ty>,
    },
    Unit,
}

/// A variant of an enum. A tuple variant's fields are named `0`, `1`, ...
#[derive(Clone, Debug, PartialEq)]
pub struct Variant {
    pub name: String,
    pub fields: Vec<(String, Ty)>,
    /// `V { a: T }` rather than `V(T)`.
    pub named: bool,
    /// The value the original language spells this variant with, when it isn't the name:
    /// a TypeScript string-literal union's string.
    pub lit: Option<String>,
}

impl Variant {
    /// The variant as Rust declares it: `Circle(u32)`, `Rect { w: u32 }`, `Empty`.
    pub fn decl(&self, prefix: &str) -> String {
        if self.fields.is_empty() {
            return self.name.clone();
        }
        let parts: Vec<String> = self
            .fields
            .iter()
            .map(|(n, t)| {
                if self.named {
                    format!("{n}: {}", t.rust(prefix))
                } else {
                    t.rust(prefix)
                }
            })
            .collect();
        if self.named {
            format!("{} {{ {} }}", self.name, parts.join(", "))
        } else {
            format!("{}({})", self.name, parts.join(", "))
        }
    }
}

impl Ty {
    pub fn is_borrowed(&self) -> bool {
        matches!(
            self,
            Ty::Str { borrowed: true } | Ty::List { borrowed: true, .. } | Ty::Ref(_)
        )
    }

    /// Whether the type, or a part of it, is borrowed.
    fn has_borrow(&self) -> bool {
        self.is_borrowed() || self.children().iter().any(|c| c.has_borrow())
    }

    fn children(&self) -> Vec<&Ty> {
        match self {
            Ty::List { elem, .. } | Ty::Array { elem, .. } => vec![elem],
            Ty::Option(t) | Ty::Ref(t) | Ty::Var { stands: t, .. } => vec![t],
            Ty::Result(a, b) => vec![a, b],
            Ty::Tuple(ts) => ts.iter().collect(),
            Ty::Struct { fields, .. } => fields.iter().map(|(_, t)| t).collect(),
            Ty::Enum { variants, .. } => variants
                .iter()
                .flat_map(|v| v.fields.iter().map(|(_, t)| t))
                .collect(),
            _ => vec![],
        }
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
            Ty::Array { elem, len } => Ty::Array {
                elem: Box::new(elem.owned()),
                len: *len,
            },
            Ty::Option(t) => Ty::Option(Box::new(t.owned())),
            Ty::Result(a, b) => Ty::Result(Box::new(a.owned()), Box::new(b.owned())),
            Ty::Tuple(ts) => Ty::Tuple(ts.iter().map(Ty::owned).collect()),
            Ty::Ref(t) => t.owned(),
            Ty::Var { stands, .. } => stands.owned(),
            t => t.clone(),
        }
    }

    /// A short, unique name for generated helper functions. Each prefix says how many names
    /// follow it, so the names can't collide.
    pub fn mangle(&self) -> String {
        match self {
            Ty::Int(k) => k.name().to_string(),
            Ty::Bool => "bool".into(),
            Ty::F64 => "f64".into(),
            Ty::Char => "char".into(),
            Ty::Str { .. } => "str".into(),
            Ty::List { elem, .. } => format!("list_{}", elem.mangle()),
            Ty::Array { elem, len } => format!("arr{len}_{}", elem.mangle()),
            Ty::Option(t) => format!("opt_{}", t.mangle()),
            Ty::Result(a, b) => format!("res_{}_{}", a.mangle(), b.mangle()),
            Ty::Tuple(ts) => format!(
                "tup{}_{}",
                ts.len(),
                ts.iter().map(Ty::mangle).collect::<Vec<_>>().join("_")
            ),
            Ty::Struct { name, .. } => format!("st_{name}"),
            Ty::Enum { name, .. } => format!("en_{name}"),
            Ty::Ref(t) | Ty::Var { stands: t, .. } => t.mangle(),
            Ty::Unit => "unit".into(),
        }
    }

    /// How contracts see the type (see the `rattle` skill's table "How clauses see values").
    pub fn antt(&self) -> String {
        match self {
            Ty::Int(k) if k.signed() => "ℤ".into(),
            Ty::Int(_) | Ty::Char => "ℕ".into(),
            Ty::Bool => "Bool".into(),
            Ty::F64 => "Float".into(),
            Ty::Str { .. } => "List ℕ".into(),
            Ty::List { elem, .. } | Ty::Array { elem, .. } => {
                format!("List {}", paren(&elem.antt()))
            }
            Ty::Option(t) => format!("Option {}", paren(&t.antt())),
            Ty::Result(a, b) => format!("Result {} {}", paren(&a.antt()), paren(&b.antt())),
            Ty::Tuple(ts) => ts
                .iter()
                .map(|t| paren(&t.antt()))
                .collect::<Vec<_>>()
                .join(" × "),
            Ty::Struct { name, .. } | Ty::Enum { name, .. } => name.clone(),
            Ty::Ref(t) => t.antt(),
            Ty::Var { name, .. } => name.clone(),
            Ty::Unit => "⊤".into(),
        }
    }

    /// The names a spec file has to import for this type: `Result` and its constructors from
    /// the prelude, and structs from the port's `types`.
    pub fn antt_imports(&self, prelude: &mut Vec<String>, structs: &mut Vec<String>) {
        match self {
            Ty::Result(..) => {
                for n in ["Err", "Ok", "Result"] {
                    if !prelude.iter().any(|p| p == n) {
                        prelude.push(n.to_string());
                    }
                }
            }
            Ty::Struct { name, .. } | Ty::Enum { name, .. } if !structs.contains(name) => {
                structs.push(name.clone())
            }
            _ => {}
        }
        for c in self.children() {
            c.antt_imports(prelude, structs);
        }
    }

    /// Every enum in this type, once each, as (name, variant names).
    pub fn enums(&self, out: &mut Vec<(String, Vec<String>)>) {
        if let Ty::Enum { name, variants } = self
            && !out.iter().any(|(n, _)| n == name)
        {
            out.push((
                name.clone(),
                variants.iter().map(|v| v.name.clone()).collect(),
            ));
        }
        for c in self.children() {
            c.enums(out);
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
            Ty::Char => json!({"k": "char"}),
            Ty::Str { .. } => json!({"k": "str"}),
            Ty::List { elem, .. } => json!({"k": "list", "elem": elem.descriptor()}),
            Ty::Array { elem, len } => {
                json!({"k": "list", "elem": elem.descriptor(), "len": len})
            }
            Ty::Option(t) => json!({"k": "opt", "inner": t.descriptor()}),
            Ty::Result(a, b) => json!({"k": "res", "ok": a.descriptor(), "err": b.descriptor()}),
            Ty::Tuple(ts) => {
                json!({"k": "tup", "elems": ts.iter().map(Ty::descriptor).collect::<Vec<_>>()})
            }
            Ty::Struct { name, fields } => json!({
                "k": "struct",
                "name": name,
                "fields": fields.iter().map(|(n, t)| json!([n, t.descriptor()])).collect::<Vec<_>>(),
            }),
            Ty::Enum { name, variants } => json!({
                "k": "enum",
                // Each value is an object of one of the original's classes.
                "any": crate::objects::is_any(self),
                "name": name,
                "variants": variants.iter().map(|v| json!({
                    "name": v.name,
                    "named": v.named,
                    "lit": v.lit,
                    "fields": v.fields.iter().map(|(n, t)| json!([n, t.descriptor()])).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
            }),
            Ty::Ref(t) | Ty::Var { stands: t, .. } => t.descriptor(),
            Ty::Unit => json!({"k": "unit"}),
        }
    }

    /// How many values the type has, if it has few: small integers, bools, units, enums, options,
    /// tuples, structs, results and arrays of those. None for larger numbers, text and lists.
    pub fn cardinality(&self) -> Option<u128> {
        fn product<'a>(ts: impl Iterator<Item = &'a Ty>) -> Option<u128> {
            let mut n = 1u128;
            for t in ts {
                n = n.checked_mul(t.cardinality()?)?;
            }
            Some(n)
        }
        match self {
            Ty::Int(IntKind::U8 | IntKind::I8) => Some(256),
            Ty::Int(IntKind::U16 | IntKind::I16) => Some(65536),
            Ty::Bool => Some(2),
            Ty::Unit => Some(1),
            Ty::Option(t) => t.cardinality()?.checked_add(1),
            Ty::Ref(t) | Ty::Var { stands: t, .. } => t.cardinality(),
            Ty::Result(a, b) => a.cardinality()?.checked_add(b.cardinality()?),
            Ty::Tuple(ts) => product(ts.iter()),
            Ty::Struct { fields, .. } => product(fields.iter().map(|(_, t)| t)),
            Ty::Array { elem, len } => elem.cardinality()?.checked_pow(u32::try_from(*len).ok()?),
            Ty::Enum { variants, .. } => variants.iter().try_fold(0u128, |acc, v| {
                acc.checked_add(product(v.fields.iter().map(|(_, t)| t))?)
            }),
            _ => None,
        }
    }

    pub fn contains_f64(&self) -> bool {
        matches!(self, Ty::F64) || self.children().iter().any(|c| c.contains_f64())
    }

    pub fn contains_signed(&self) -> bool {
        matches!(self, Ty::Int(k) if k.signed())
            || self.children().iter().any(|c| c.contains_signed())
    }

    pub fn contains_result(&self) -> bool {
        matches!(self, Ty::Result(..)) || self.children().iter().any(|c| c.contains_result())
    }

    /// The type in Rust syntax, with structs named under `prefix` (`port::Point`).
    pub fn rust(&self, prefix: &str) -> String {
        match self {
            Ty::Int(k) => k.name().into(),
            Ty::Bool => "bool".into(),
            Ty::F64 => "f64".into(),
            Ty::Char => "char".into(),
            Ty::Str { borrowed: true } => "&str".into(),
            Ty::Str { borrowed: false } => "String".into(),
            Ty::List {
                elem,
                borrowed: true,
                vec_ref: true,
            } => format!("&Vec<{}>", elem.rust(prefix)),
            Ty::List {
                elem,
                borrowed: true,
                vec_ref: false,
            } => format!("&[{}]", elem.rust(prefix)),
            Ty::List { elem, .. } => format!("Vec<{}>", elem.rust(prefix)),
            Ty::Array { elem, len } => format!("[{}; {len}]", elem.rust(prefix)),
            Ty::Option(t) => format!("Option<{}>", t.rust(prefix)),
            Ty::Result(a, b) => format!("Result<{}, {}>", a.rust(prefix), b.rust(prefix)),
            Ty::Tuple(ts) => format!(
                "({})",
                ts.iter()
                    .map(|t| t.rust(prefix))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Ty::Struct { name, .. } | Ty::Enum { name, .. } if prefix.is_empty() => name.clone(),
            Ty::Struct { name, .. } | Ty::Enum { name, .. } => format!("{prefix}::{name}"),
            Ty::Ref(t) => format!("&{}", t.rust(prefix)),
            Ty::Var { name, .. } => name.clone(),
            Ty::Unit => "()".into(),
        }
    }

    /// Every struct and enum this type mentions, each after the types its fields use.
    pub fn collect_structs(&self, out: &mut Vec<Ty>) {
        for c in self.children() {
            c.collect_structs(out);
        }
        if let Ty::Struct { name, .. } | Ty::Enum { name, .. } = self
            && !out.iter().any(|t| t.decl_name() == Some(name))
        {
            out.push(self.clone());
        }
    }

    fn decl_name(&self) -> Option<&String> {
        match self {
            Ty::Struct { name, .. } | Ty::Enum { name, .. } => Some(name),
            _ => None,
        }
    }

    /// The declaration of a struct or enum, as `--types` and the manifest write it. Variants
    /// spelled otherwise in the original carry `#[wire("..")]`.
    pub fn decl_text(&self) -> Option<String> {
        match self {
            Ty::Struct { name, fields } => {
                let fields: Vec<(String, String)> = fields
                    .iter()
                    .map(|(n, t)| (n.clone(), t.to_string()))
                    .collect();
                Some(StructDecl::new(name, fields).text())
            }
            Ty::Enum { name, variants } => {
                let vs: Vec<String> = variants
                    .iter()
                    .map(|v| match &v.lit {
                        Some(l) => format!("#[wire({l:?})] {}", v.decl("")),
                        None => v.decl(""),
                    })
                    .collect();
                Some(format!("enum {name} {{ {} }}", vs.join(", ")))
            }
            _ => None,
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
        write!(f, "{}", self.rust(""))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub name: String,
    pub ty: Ty,
    /// A `&mut` parameter. Its type is then the owned type (`Vec<T>`, `String`, `Point`), or
    /// a borrowed list for `&mut [T]`. Its value after the call is part of the output.
    pub mutable: bool,
}

impl Param {
    pub fn new(name: impl Into<String>, ty: Ty) -> Param {
        Param {
            name: name.into(),
            ty,
            mutable: false,
        }
    }

    pub fn ty_text(&self) -> String {
        match (&self.ty, self.mutable) {
            (Ty::List { elem, .. }, true) if self.ty.is_borrowed() => format!("&mut [{elem}]"),
            (t, true) => format!("&mut {t}"),
            (t, false) => t.to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Signature {
    pub name: String,
    pub params: Vec<Param>,
    pub ret: Ty,
    /// It is a program that reads files, whose port says which in a second function
    /// ([`Signature::files`]).
    pub reads_files: bool,
    /// The form with type parameters, if it has any: `params` and `ret` have a type in the
    /// place of each.
    pub generic: Option<Box<crate::generics::Generic>>,
}

impl fmt::Display for Signature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "fn {}{}(", self.name, self.angle())?;
        for (i, p) in self.port_params().iter().enumerate() {
            if i > 0 {
                write!(f, ", ")?;
            }
            write!(f, "{}: {}", p.name, p.ty_text())?;
        }
        write!(f, ")")?;
        if self.ret != Ty::Unit {
            write!(f, " -> {}", self.port_ret())?;
        }
        Ok(())
    }
}

/// A struct or enum declaration as written, before its field types are resolved.
#[derive(Clone, Debug, PartialEq)]
pub struct StructDecl {
    pub name: String,
    pub fields: Vec<(String, String)>,
    /// For an enum: its variants (and `fields` is empty).
    pub variants: Option<Vec<VariantDecl>>,
    /// For `type T = u8`: the type that stands for a type parameter.
    pub alias: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VariantDecl {
    pub name: String,
    pub fields: Vec<(String, String)>,
    pub named: bool,
    pub lit: Option<String>,
}

impl StructDecl {
    pub fn new(name: &str, fields: Vec<(String, String)>) -> StructDecl {
        StructDecl {
            name: name.to_string(),
            fields,
            variants: None,
            alias: None,
        }
    }

    pub fn alias(name: &str, stands: &str) -> StructDecl {
        StructDecl {
            alias: Some(stands.to_string()),
            ..StructDecl::new(name, vec![])
        }
    }

    pub fn text(&self) -> String {
        if let Some(t) = &self.alias {
            return format!("type {} = {t}", self.name);
        }
        if let Some(vs) = &self.variants {
            let vs: Vec<String> = vs
                .iter()
                .map(|v| {
                    let wire = match &v.lit {
                        Some(l) => format!("#[wire({l:?})] "),
                        None => String::new(),
                    };
                    let parts: Vec<String> = v
                        .fields
                        .iter()
                        .map(|(n, t)| {
                            if v.named {
                                format!("{n}: {t}")
                            } else {
                                t.clone()
                            }
                        })
                        .collect();
                    match (parts.is_empty(), v.named) {
                        (true, _) => format!("{wire}{}", v.name),
                        (false, true) => format!("{wire}{} {{ {} }}", v.name, parts.join(", ")),
                        (false, false) => format!("{wire}{}({})", v.name, parts.join(", ")),
                    }
                })
                .collect();
            return format!("enum {} {{ {} }}", self.name, vs.join(", "));
        }
        let fields: Vec<String> = self
            .fields
            .iter()
            .map(|(n, t)| format!("{n}: {t}"))
            .collect();
        format!("struct {} {{ {} }}", self.name, fields.join(", "))
    }
}

impl Signature {
    #[cfg(test)]
    pub fn parse(text: &str) -> Result<Signature> {
        Signature::parse_with(text, &[])
    }

    /// Parses a signature whose types may name the structs in `env`.
    pub fn parse_with(text: &str, env: &[StructDecl]) -> Result<Signature> {
        let t = text.trim();
        let t = without_visibility(t);
        let t = t
            .strip_prefix("fn ")
            .with_context(|| format!("a signature starts with `fn`: {text}"))?;
        let (t, vars) = crate::generics::split(&collapse_ws(t))?;
        let t = t.as_str();
        let env = &crate::generics::stand_ins(&vars, env)?;
        let open = t.find('(').context("missing `(` in signature")?;
        let name = t[..open].trim().to_string();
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
            let param = parse_param(pname, part[colon + 1..].trim(), env)
                .with_context(|| format!("in parameter `{pname}`"))?;
            params.push(param);
        }
        let rest = t[close + 1..].trim();
        let rest = rest
            .trim_end_matches('{')
            .trim()
            .trim_end_matches(';')
            .trim();
        let ret = if let Some(r) = rest.strip_prefix("->") {
            // Stop at a contract clause, if a whole Rattle header was given.
            let r = cut_at_clause(r);
            parse_ty_in(r.trim(), env).context("in the return type")?
        } else {
            Ty::Unit
        };
        if ret.has_borrow() {
            bail!("a borrowed return type (`{ret}`) can't be bridged; return an owned value");
        }
        crate::generics::both_forms(
            Signature {
                name,
                params,
                ret,
                reads_files: false,
                generic: None,
            },
            vars,
            env,
        )
    }

    /// The same, as a program's.
    pub fn of_program(mut self) -> Signature {
        self.reads_files = crate::program::Shape::of(&self).files;
        self
    }

    /// The function that says which files a program reads, if it reads any.
    pub fn files(&self) -> Option<Signature> {
        self.reads_files.then(|| {
            Signature::parse_with(&crate::program::files_signature(&self.name), &[])
                .expect("a fixed signature")
        })
    }

    /// The functions that a unit's contract is on: its own, after the one that says which files
    /// it reads.
    pub fn functions(&self) -> Vec<Signature> {
        self.files().into_iter().chain([self.clone()]).collect()
    }

    /// The arguments as a clause names them: `x`, `xs.now` for a `&`, `v.old` for a `&mut`.
    pub fn clause_args(&self) -> Vec<String> {
        self.params
            .iter()
            .map(|p| {
                if p.mutable {
                    format!("{}.old", p.name)
                } else if p.ty.is_borrowed() {
                    format!("{}.now", p.name)
                } else {
                    p.name.clone()
                }
            })
            .collect()
    }

    pub fn mutables(&self) -> Vec<&Param> {
        self.params.iter().filter(|p| p.mutable).collect()
    }

    /// What a call gives back: the return value, and then the final value of each `&mut`
    /// parameter, as a tuple. Without `&mut` parameters it is just the return type.
    pub fn out_ty(&self) -> Ty {
        let muts = self.mutables();
        if muts.is_empty() {
            return self.ret.clone();
        }
        let mut ts = vec![self.ret.clone()];
        ts.extend(muts.iter().map(|p| p.ty.owned()));
        Ty::Tuple(ts)
    }

    pub fn contains_f64(&self) -> bool {
        self.ret.contains_f64() || self.params.iter().any(|p| p.ty.contains_f64())
    }

    /// How many argument lists the function takes, if that is few (see `Ty::cardinality`).
    pub fn input_count(&self) -> Option<u128> {
        self.params
            .iter()
            .try_fold(1u128, |acc, p| acc.checked_mul(p.ty.cardinality()?))
    }

    /// The declarations of every struct the signature uses, each after those it depends on, and
    /// then what stands for each type parameter.
    pub fn struct_decls(&self) -> Vec<String> {
        let mut found = Vec::new();
        for p in &self.params {
            p.ty.collect_structs(&mut found);
        }
        self.ret.collect_structs(&mut found);
        for v in self.vars() {
            v.stands.collect_structs(&mut found);
        }
        let mut out: Vec<String> = found.iter().filter_map(Ty::decl_text).collect();
        out.extend(
            self.vars()
                .iter()
                .map(|v| StructDecl::alias(&v.name, &v.stands.to_string()).text()),
        );
        out
    }
}

fn parse_param(pname: &str, ty_text: &str, env: &[StructDecl]) -> Result<Param> {
    let ty_text = strip_lifetimes(ty_text.trim());
    if let Some(inner) = ty_text.strip_prefix("&mut ") {
        let inner = inner.trim();
        let ty = if let Some(elem) = inner.strip_prefix('[').and_then(|r| r.strip_suffix(']'))
            && !elem.contains(';')
        {
            Ty::List {
                elem: Box::new(parse_ty_in(elem, env)?),
                borrowed: true,
                vec_ref: false,
            }
        } else {
            let t = parse_ty_in(inner, env)?;
            if t.has_borrow() {
                bail!(
                    "`&mut {inner}` can't be bridged: a `&mut` parameter has to own its value (`&mut String`, `&mut Vec<T>`, `&mut [T]`)"
                );
            }
            t
        };
        if let Ty::List { elem, .. } = &ty
            && elem.has_borrow()
        {
            bail!("a list of borrowed values can't be bridged");
        }
        return Ok(Param {
            name: pname.to_string(),
            ty,
            mutable: true,
        });
    }
    let ty = parse_ty_in(&ty_text, env)?;
    let inner_borrow = match &ty {
        Ty::List { elem, .. } => elem.has_borrow(),
        Ty::Ref(t) => t.has_borrow(),
        Ty::Str { .. } => false,
        t => t.has_borrow(),
    };
    if inner_borrow {
        bail!("`{ty}` holds a borrowed value, which can't be bridged; use owned values inside");
    }
    Ok(Param::new(pname, ty))
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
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

#[cfg(test)]
pub fn parse_ty(s: &str) -> Result<Ty> {
    parse_ty_in(s, &[])
}

pub fn parse_ty_in(s: &str, env: &[StructDecl]) -> Result<Ty> {
    resolve(s, env, 0)
}

fn resolve(s: &str, env: &[StructDecl], depth: usize) -> Result<Ty> {
    if depth > 32 {
        bail!("types nest too deeply (is a struct recursive? recursive types can't be bridged)");
    }
    let s = s.trim();
    // Drop lifetimes: `&'a str` → `&str`.
    let s = strip_lifetimes(s);
    let s = s.as_str();
    let sub = |t: &str| resolve(t, env, depth + 1);
    if s == "()" || s.is_empty() {
        return Ok(Ty::Unit);
    }
    if let Some(k) = IntKind::parse(s) {
        return Ok(Ty::Int(k));
    }
    match s {
        "bool" => return Ok(Ty::Bool),
        "f64" => return Ok(Ty::F64),
        "char" => return Ok(Ty::Char),
        "String" => return Ok(Ty::Str { borrowed: false }),
        "&str" | "&String" => return Ok(Ty::Str { borrowed: true }),
        "f32" => bail!("f32 isn't supported by the wire format yet; use f64"),
        _ => {}
    }
    if let Some(inner) = s.strip_prefix("&mut ") {
        bail!("`&mut {inner}` is only bridged as a parameter, not inside another type");
    }
    if let Some(inner) = s.strip_prefix("&[").and_then(|r| r.strip_suffix(']'))
        && !inner.contains(';')
    {
        return Ok(Ty::List {
            elem: Box::new(sub(inner)?),
            borrowed: true,
            vec_ref: false,
        });
    }
    if let Some(inner) = s.strip_prefix("&Vec<").and_then(|r| r.strip_suffix('>')) {
        return Ok(Ty::List {
            elem: Box::new(sub(inner)?),
            borrowed: true,
            vec_ref: true,
        });
    }
    if let Some(inner) = s.strip_prefix('&') {
        let t = sub(inner)?;
        if t.is_borrowed() {
            bail!("`&{inner}` borrows a borrow, which can't be bridged");
        }
        return Ok(Ty::Ref(Box::new(t)));
    }
    if let Some(inner) = generic(s, "Vec") {
        return Ok(Ty::List {
            elem: Box::new(sub(inner)?),
            borrowed: false,
            vec_ref: false,
        });
    }
    if let Some(inner) = generic(s, "Box") {
        bail!("`Box<{inner}>` can't be bridged; take the value itself");
    }
    if let Some(inner) = generic(s, "Option") {
        let t = sub(inner)?;
        if matches!(t, Ty::Option(_)) {
            bail!("nested Option can't be bridged");
        }
        return Ok(Ty::Option(Box::new(t)));
    }
    if let Some(inner) = generic(s, "Result") {
        let parts = split_top(inner, ',');
        if parts.len() != 2 {
            bail!("`Result<{inner}>` needs both types, as in Result<u32, String>");
        }
        return Ok(Ty::Result(
            Box::new(sub(&parts[0])?),
            Box::new(sub(&parts[1])?),
        ));
    }
    if let Some(inner) = s.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        let parts = split_top(inner, ';');
        if parts.len() != 2 {
            bail!("`[{inner}]` is a slice: write `&[{inner}]`, or `[T; N]` for an array");
        }
        let len: usize = parts[1]
            .trim()
            .parse()
            .with_context(|| format!("the length of `{s}` has to be a number"))?;
        if len > MAX_ARRAY {
            bail!("arrays longer than {MAX_ARRAY} can't be bridged; take a slice");
        }
        return Ok(Ty::Array {
            elem: Box::new(sub(&parts[0])?),
            len,
        });
    }
    if let Some(inner) = s.strip_prefix('(').and_then(|r| r.strip_suffix(')')) {
        let parts: Vec<String> = split_top(inner, ',')
            .into_iter()
            .filter(|p| !p.trim().is_empty())
            .collect();
        if parts.len() == 1 {
            return sub(&parts[0]);
        }
        let ts = parts.iter().map(|p| sub(p)).collect::<Result<Vec<_>>>()?;
        return Ok(Ty::Tuple(ts));
    }
    // A struct, possibly named with a path: `crate::geo::Point`.
    let last = s.rsplit("::").next().unwrap_or(s);
    if is_ident(last) {
        if let Some(t) = env
            .iter()
            .find(|d| d.name == last)
            .and_then(|d| d.alias.as_ref())
        {
            return Ok(Ty::Var {
                name: last.to_string(),
                stands: Box::new(sub(t)?),
            });
        }
        if let Some(d) = env.iter().find(|d| d.name == last)
            && let Some(vs) = &d.variants
        {
            let mut variants = Vec::new();
            for v in vs {
                let mut fields = Vec::new();
                for (n, t) in &v.fields {
                    let ft =
                        sub(t).with_context(|| format!("in variant `{}` of `{last}`", v.name))?;
                    if ft.has_borrow() {
                        bail!(
                            "variant `{}` of `{last}` borrows, which can't be bridged",
                            v.name
                        );
                    }
                    fields.push((n.clone(), ft));
                }
                variants.push(Variant {
                    name: v.name.clone(),
                    fields,
                    named: v.named,
                    lit: v.lit.clone(),
                });
            }
            if variants.is_empty() {
                bail!("`{last}` has no variants, so it has no values");
            }
            return Ok(Ty::Enum {
                name: last.to_string(),
                variants,
            });
        }
        if let Some(d) = env.iter().find(|d| d.name == last) {
            let mut fields = Vec::new();
            for (n, t) in &d.fields {
                let ft = sub(t).with_context(|| format!("in field `{n}` of `{last}`"))?;
                if ft.has_borrow() {
                    bail!("field `{n}` of `{last}` is borrowed, which can't be bridged");
                }
                fields.push((n.clone(), ft));
            }
            if fields.is_empty() {
                bail!("`{last}` has no fields to compare");
            }
            return Ok(Ty::Struct {
                name: last.to_string(),
                fields,
            });
        }
        if last.starts_with(|c: char| c.is_ascii_uppercase()) {
            bail!(
                "type `{s}` isn't declared: pass its declaration with --types \"struct {last} {{ field: T, .. }}\""
            );
        }
    }
    bail!(
        "type `{s}` isn't supported by the wire format. Supported: integers, bool, f64, char, String/&str, Vec<T>/&[T], [T; N], tuples, Option<T>, Result<T, E>, plain structs, ()"
    )
}

/// `Name<inner>` → `inner`.
fn generic<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    s.strip_prefix(name)?.strip_prefix('<')?.strip_suffix('>')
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
    let out = out.replace("& ", "&").replace("&mut", "&mut ");
    // `&mut  T` from the line above.
    out.replace("&mut  ", "&mut ")
}

/// Reads `struct Name { field: T, .. }` declarations from Rust text. Tuple structs, unit
/// structs and generic structs are skipped: they can't be bridged as plain data.
pub fn parse_structs(text: &str) -> Vec<StructDecl> {
    let code = crate::source::mask(text);
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = crate::source::find_word(&code, "struct", from) {
        from = at + 6;
        let rest = &code[from..];
        let name_len = rest
            .trim_start()
            .find(|c: char| !(c == '_' || c.is_ascii_alphanumeric()))
            .unwrap_or(rest.trim_start().len());
        let lead = rest.len() - rest.trim_start().len();
        let name = rest[lead..lead + name_len].to_string();
        let after = rest[lead + name_len..].trim_start();
        if !is_ident(&name) || !after.starts_with('{') {
            continue;
        }
        let open = from + lead + name_len + (rest[lead + name_len..].len() - after.len());
        let Some(close) = matching(&code, open) else {
            continue;
        };
        let body = &code[open + 1..close];
        let mut fields = Vec::new();
        let mut ok = true;
        for part in split_top(&strip_attrs(body), ',') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let part = without_visibility(part);
            let Some((n, t)) = part.split_once(':') else {
                ok = false;
                break;
            };
            fields.push((
                n.trim().to_string(),
                crate::source::collapse(t.trim()).to_string(),
            ));
        }
        if ok && !fields.is_empty() {
            out.push(StructDecl::new(&name, fields));
        }
        from = close;
    }
    out.extend(parse_enums(text, &code));
    out
}

/// Rust enum declarations: unit, tuple and struct variants, without generics. A variant may
/// carry `#[wire("..")]`, the value the original spells it with.
fn parse_enums(text: &str, code: &str) -> Vec<StructDecl> {
    let mut out = Vec::new();
    let mut from = 0;
    'decls: while let Some(at) = crate::source::find_word(code, "enum", from) {
        from = at + 4;
        let rest = code[from..].trim_start();
        let name: String = rest
            .chars()
            .take_while(|c| *c == '_' || c.is_ascii_alphanumeric())
            .collect();
        let after = rest[name.len()..].trim_start();
        if !is_ident(&name) || !after.starts_with('{') {
            continue;
        }
        let open = code.len() - after.len();
        let Some(close) = matching(code, open) else {
            continue;
        };
        let mut variants = Vec::new();
        // Split the body at top-level commas, keeping offsets to read `#[wire("..")]`.
        let mut start = open + 1;
        let mut depth = 0i32;
        let b = code.as_bytes();
        let mut parts = Vec::new();
        for (i, &c) in b.iter().enumerate().take(close).skip(open + 1) {
            match c {
                b'(' | b'[' | b'{' | b'<' => depth += 1,
                b')' | b']' | b'}' | b'>' => depth -= 1,
                b',' if depth == 0 => {
                    parts.push((start, i));
                    start = i + 1;
                }
                _ => {}
            }
        }
        parts.push((start, close));
        for (a, z) in parts {
            let masked = &code[a..z];
            if masked.trim().is_empty() {
                continue;
            }
            let mut lit = None;
            if let Some(w) = masked.find("#[wire(") {
                let q1 = text[a + w..z].find('"').map(|q| a + w + q + 1);
                let q2 = q1.and_then(|q| text[q..z].find('"').map(|e| q + e));
                if let (Some(q1), Some(q2)) = (q1, q2) {
                    lit = Some(text[q1..q2].to_string());
                }
            }
            let v = strip_attrs(masked);
            let v = v.trim();
            let vname: String = v
                .chars()
                .take_while(|c| *c == '_' || c.is_ascii_alphanumeric())
                .collect();
            if !is_ident(&vname) {
                continue 'decls;
            }
            let body = v[vname.len()..].trim();
            let (fields, named) = if let Some(inner) =
                body.strip_prefix('(').and_then(|r| r.strip_suffix(')'))
            {
                let fs: Vec<(String, String)> = split_top(inner, ',')
                    .iter()
                    .map(|t| t.trim())
                    .filter(|t| !t.is_empty())
                    .enumerate()
                    .map(|(i, t)| (i.to_string(), crate::source::collapse(t)))
                    .collect();
                (fs, false)
            } else if let Some(inner) = body.strip_prefix('{').and_then(|r| r.strip_suffix('}')) {
                let mut fs = Vec::new();
                for part in split_top(inner, ',') {
                    let part = part.trim();
                    if part.is_empty() {
                        continue;
                    }
                    let Some((n, t)) = part.split_once(':') else {
                        continue 'decls;
                    };
                    fs.push((n.trim().to_string(), crate::source::collapse(t.trim())));
                }
                (fs, true)
            } else if body.is_empty() || body.starts_with('=') {
                (vec![], false)
            } else {
                continue 'decls;
            };
            variants.push(VariantDecl {
                name: vname,
                fields,
                named,
                lit,
            });
        }
        if !variants.is_empty() {
            out.push(StructDecl {
                name,
                fields: vec![],
                variants: Some(variants),
                alias: None,
            });
        }
        from = close;
    }
    out
}

/// Removes `#[..]` attributes from a struct's body, which is already masked.
fn strip_attrs(body: &str) -> String {
    let mut out = String::new();
    let b = body.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'#'
            && b.get(i + 1) == Some(&b'[')
            && let Some(close) = matching(body, i + 1)
        {
            i = close + 1;
            continue;
        }
        let ch = body[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Reads declarations given on the command line or kept in a manifest. Each is
/// `struct Name { field: T, .. }`; several can be given in one text.
pub fn parse_decls(texts: &[String]) -> Result<Vec<StructDecl>> {
    let mut out = Vec::new();
    for t in texts {
        if let Some((name, stands)) = t
            .trim()
            .strip_prefix("type ")
            .and_then(|r| r.trim_end().trim_end_matches(';').split_once('='))
            && is_ident(name.trim())
        {
            out.push(StructDecl::alias(name.trim(), stands.trim()));
            continue;
        }
        let found = parse_structs(t);
        if found.is_empty() {
            bail!(
                "`{t}` isn't a declaration like `struct Point {{ x: i32, y: i32 }}`, `enum Dir {{ Up, Down }}` or `type T = u32`"
            );
        }
        out.extend(found);
    }
    Ok(out)
}

/// What inference found: the signature, and the declarations of the structs it uses.
pub struct Inferred {
    pub sig: Signature,
    pub types: Vec<String>,
}

/// Infers a signature from the original's source, for the languages that carry types.
/// `extra` declarations take precedence over structs found in the source.
pub fn infer(lang: &str, source: &str, function: &str, extra: &[StructDecl]) -> Result<Inferred> {
    let mut env: Vec<StructDecl> = extra.to_vec();
    for d in source_structs(lang, source) {
        if !env.iter().any(|e| e.name == d.name) {
            env.push(d);
        }
    }
    let sig = match lang {
        _ if split_method(function).is_some() => {
            let (ty, method) = split_method(function).unwrap();
            infer_method(lang, source, ty, method, &env)?
        }
        "rust" => infer_rust(source, function, &env)?,
        "python" | "typescript" | "javascript" => {
            // A base class among the types is a type parameter, as `S: Shape` in the port.
            let (text, vars) =
                crate::objects::classes_as_parameters(lang, source, function, &mut env)?;
            let sig = if lang == "python" {
                infer_python(&text, function, &env, None)?
            } else {
                infer_ts(&text, function, &env, None)?
            };
            crate::generics::both_forms(sig, vars, &env)?.with_clones()
        }
        "c" => crate::native::infer_c(source, function)?,
        "go" => crate::native::infer_go(source, function, extra)?.with_clones(),
        other => {
            bail!("can't infer a signature from {other}: pass --sig \"fn {function}(..) -> ..\"")
        }
    };
    let types = sig.struct_decls();
    Ok(Inferred { sig, types })
}

/// The structs that a source file declares, as Rust declarations: Rust structs, Python
/// dataclasses and named tuples, TypeScript interfaces and object types.
pub fn source_structs(lang: &str, source: &str) -> Vec<StructDecl> {
    match lang {
        "rust" => parse_structs(source),
        "python" => python_dataclasses(source),
        "typescript" | "javascript" => ts_interfaces(source),
        _ => vec![],
    }
}

fn infer_rust(source: &str, function: &str, env: &[StructDecl]) -> Result<Signature> {
    let header = crate::source::rust_fn_header(source, function)
        .with_context(|| format!("no `fn {function}` in the Rust source"))?;
    let mut env = env.to_vec();
    let header = expand_rust_aliases(source, &header);
    let header = crate::objects::as_parameters(&header, "rust", source, &mut env)?;
    Signature::parse_with(&header, &env)
}

/// The file's type aliases without parameters, `type NAME = TYPE;`, as (NAME, TYPE).
fn rust_aliases(source: &str) -> Vec<(String, String)> {
    let code = crate::source::mask(source);
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = crate::source::find_word(&code, "type", from) {
        from = at + 4;
        let rest = &code[from..];
        let Some(semi) = rest.find(';') else { break };
        let Some((name, _)) = rest[..semi].split_once('=') else {
            continue;
        };
        let name = name.trim();
        // At the top level, so not an associated type (`type Item = T;` in an impl), and not
        // a generic alias.
        let depth = code[..at].matches('{').count() as i64 - code[..at].matches('}').count() as i64;
        if depth != 0 || name.is_empty() || !name.chars().all(|c| c == '_' || c.is_alphanumeric()) {
            continue;
        }
        // The type as written, from the source rather than the masked code.
        let ty = source[from..from + semi]
            .split_once('=')
            .map_or("", |x| x.1);
        out.push((name.to_string(), ty.trim().to_string()));
    }
    out
}

/// The `const` items of Rust code at its own top level (not inside a block), as
/// `(name, item)` with the item rewritten as `const NAME: T = value;`.
pub fn rust_consts(source: &str) -> Vec<(String, String)> {
    let code = crate::source::mask(source);
    let b = code.as_bytes();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = crate::source::find_word(&code, "const", from) {
        from = at + 5;
        let depth = code[..at].matches('{').count() as i64 - code[..at].matches('}').count() as i64;
        if depth != 0 {
            continue;
        }
        // The `;` that ends the item, past any block in its value.
        let mut d = 0i64;
        let mut end = None;
        for (i, &c) in b.iter().enumerate().skip(from) {
            match c {
                b'{' | b'(' | b'[' => d += 1,
                b'}' | b')' | b']' => d -= 1,
                b';' if d == 0 => {
                    end = Some(i);
                    break;
                }
                _ => {}
            }
            if d < 0 {
                break;
            }
        }
        let Some(end) = end else { continue };
        let Some((name, rest)) = source[from..end].split_once(':') else {
            continue; // `const fn`, or a const generic
        };
        let name = name.trim();
        if name.is_empty() || !name.bytes().all(crate::source::is_ident_byte) {
            continue;
        }
        out.push((name.to_string(), format!("const {name}:{rest};")));
        from = end;
    }
    out
}

/// Whether `code` (masked) names `name` on its own: not as a path's last segment
/// (`u8::MAX`) or a field (`x.len`).
pub fn uses_name(code: &str, name: &str) -> bool {
    let mut from = 0;
    while let Some(at) = crate::source::find_word(code, name, from) {
        let before = code[..at].trim_end();
        if !before.ends_with("::") && !before.ends_with('.') {
            return true;
        }
        from = at + name.len();
    }
    false
}

/// `text` (a Rust header) with the file's type aliases spelled out, so that
/// `-> HammingResult` reads as `-> Result<usize, StrSimError>`.
pub fn expand_rust_aliases(source: &str, text: &str) -> String {
    let aliases = rust_aliases(source);
    let mut text = text.to_string();
    // An alias may name another; a cycle stops after a few rounds.
    for _ in 0..8 {
        let before = text.clone();
        for (name, ty) in &aliases {
            text = replace_word(&text, name, ty);
        }
        if text == before {
            break;
        }
    }
    text
}

/// `receiver`: the class, for a method, whose first parameter (`self`) is then an instance.
fn infer_python(
    source: &str,
    function: &str,
    env: &[StructDecl],
    receiver: Option<&str>,
) -> Result<Signature> {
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
    let aliases = type_aliases("python", source);
    let spelled = |ann: &str| expand_aliases(ann.trim(), &aliases, env);
    let mut params = Vec::new();
    for part in split_top(params_text, ',') {
        let part = part.trim();
        if part.is_empty() || part == "/" || part == "*" {
            continue;
        }
        let part = part.split('=').next().unwrap().trim();
        if let (Some(ty), true) = (receiver, params.is_empty()) {
            params.push(Param::new(part, receiver_ty(ty, env)?));
            continue;
        }
        let Some((pname, ann)) = part.split_once(':') else {
            bail!(
                "parameter `{part}` of `{function}` has no type hint: add one, or pass --sig \"fn {function}(..) -> ..\""
            );
        };
        params.push(Param::new(pname.trim(), py_ty(&spelled(ann), true, env)?));
    }
    let ret = match ret_text.strip_prefix("->") {
        Some(r) => py_ty(&spelled(r), false, env)?,
        None => bail!("`{function}` has no return annotation: add one, or pass --sig"),
    };
    mark_changed(&mut params, python_body(source, start));
    Ok(method_signature(function, params, ret, receiver))
}

/// `Rect.area` names a method: its type and its name.
pub fn split_method(function: &str) -> Option<(&str, &str)> {
    let (ty, method) = function.split_once('.')?;
    (is_ident(ty) && is_ident(method)).then_some((ty, method))
}

/// The port's function for a method: `Rect.area` is `rect_area`.
pub fn method_unit(ty: &str, method: &str) -> String {
    // `snake_case` keeps a keyword apart with a `_` (`box_`), which a prefix doesn't need.
    let ty = crate::native::snake_case(ty);
    format!("{}_{method}", ty.trim_end_matches('_'))
}

/// The name of a method's receiver as the port's first parameter: `rect` for a `Rect`.
pub fn receiver_name(ty: &str) -> String {
    crate::native::snake_case(ty)
}

fn receiver_ty(ty: &str, env: &[StructDecl]) -> Result<Ty> {
    if !env.iter().any(|d| d.name == ty) {
        bail!(
            "can't read the fields of `{ty}`: declare them with --types \"struct {ty} {{ .. }}\""
        );
    }
    Ok(Ty::Ref(Box::new(resolve(ty, env, 0)?)))
}

/// A method's signature as a free function: the receiver, if any, is its first parameter,
/// named after the type.
fn method_signature(
    function: &str,
    mut params: Vec<Param>,
    ret: Ty,
    receiver: Option<&str>,
) -> Signature {
    let name = match receiver {
        Some(ty) => {
            if let Some(first) = params.first_mut() {
                first.name = receiver_name(ty);
            }
            method_unit(ty, function)
        }
        None => function.to_string(),
    };
    Signature {
        name,
        params,
        ret,
        reads_files: false,
        generic: None,
    }
}

/// A method's signature, read from the class (Python, TypeScript) or `impl` block (Rust) of
/// `ty`. A static method has no receiver, but its unit is still named after the type.
fn infer_method(
    lang: &str,
    source: &str,
    ty: &str,
    method: &str,
    env: &[StructDecl],
) -> Result<Signature> {
    let unit = method_unit(ty, method);
    match lang {
        "python" => {
            let class = python_class(source, ty)
                .with_context(|| format!("no `class {ty}` in the Python source"))?;
            let needle = format!("def {method}(");
            let at = class
                .find(&needle)
                .with_context(|| format!("no method `{method}` in class `{ty}`"))?;
            let decorator = class[..at].trim_end().lines().last().unwrap_or("").trim();
            match decorator {
                "@staticmethod" => Ok(Signature {
                    name: unit,
                    ..infer_python(class, method, env, None)?
                }),
                "@classmethod" | "@property" => bail!(
                    "`{ty}.{method}` is a {}: plain and static methods are bridged; for this one, wrap it in a function",
                    &decorator[1..]
                ),
                _ => infer_python(class, method, env, Some(ty)),
            }
        }
        "typescript" | "javascript" => {
            let (text, is_static) = ts_method(source, ty, method)
                .with_context(|| format!("no method `{method}` in class `{ty}`"))?;
            if is_static {
                Ok(Signature {
                    name: unit,
                    ..infer_ts(&text, method, env, None)?
                })
            } else {
                infer_ts(&text, method, env, Some(ty))
            }
        }
        "rust" => {
            let item = rust_method_as_fn(source, ty, method)
                .with_context(|| format!("no method `{method}` in an `impl {ty}` block"))?;
            let header = crate::source::rust_fn_header(&item, &unit)
                .with_context(|| format!("can't read the header of `{ty}::{method}`"))?;
            Signature::parse_with(&expand_rust_aliases(source, &header), env)
        }
        "go" => crate::native::infer_go(source, &format!("{ty}.{method}"), env),
        other => bail!(
            "methods are bridged from Python, TypeScript, Rust and Go; for {other}, wrap the method in a function, or use --original-cmd"
        ),
    }
}

/// The body of `class ty` in Python source: the lines after its header, indented further.
fn python_class<'a>(source: &'a str, ty: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(off) = source[from..].find(&format!("class {ty}")) {
        let at = from + off;
        from = at + 1;
        let line_start = at == 0 || source.as_bytes()[at - 1] == b'\n';
        let after = source[at + 6 + ty.len()..].trim_start();
        if line_start && (after.starts_with(':') || after.starts_with('(')) {
            return Some(python_body(source, at));
        }
    }
    None
}

/// A TypeScript method as a function declaration (`function name(..): T { .. }`), and whether
/// it is static.
fn ts_method(source: &str, ty: &str, method: &str) -> Option<(String, bool)> {
    let code = crate::source::mask(source);
    let mut from = 0;
    while let Some(at) = crate::source::find_word(&code, "class", from) {
        from = at + 5;
        let rest = code[from..].trim_start();
        if !rest.starts_with(ty) || crate::source::find_word(rest, ty, 0) != Some(0) {
            continue;
        }
        let open = from + code[from..].find('{')?;
        let close = crate::source::matching(&code, open)?;
        // Members are at depth 1 of the class's braces.
        let mut depth = 0i32;
        let b = code.as_bytes();
        let mut i = open;
        while i < close {
            match b[i] {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ => {}
            }
            if depth == 1
                && code[i..].starts_with(method)
                && crate::source::find_word(&code[i..], method, 0) == Some(0)
                && !crate::source::is_ident_byte(b[i - 1])
                && b[i - 1] != b'.'
                && code[i + method.len()..].trim_start().starts_with('(')
            {
                let line_start = code[..i].rfind(['\n', ';', '{', '}']).map_or(0, |p| p + 1);
                let modifiers = &code[line_start..i];
                let is_static = crate::source::find_word(modifiers, "static", 0).is_some();
                if crate::source::find_word(modifiers, "get", 0).is_some()
                    || crate::source::find_word(modifiers, "set", 0).is_some()
                {
                    return None;
                }
                return Some((format!("function {}", &source[i..close]), is_static));
            }
            i += 1;
        }
    }
    None
}

/// A method of an `impl ty` block as a free function for the port: the receiver is a first
/// parameter named after the type (`rect: &Rect` for `&self`), `self` in the body is renamed to
/// match, and `Self` is spelled out. None if there is no such method.
pub fn rust_method_as_fn(source: &str, ty: &str, method: &str) -> Option<String> {
    let code = crate::source::mask(source);
    let mut from = 0;
    while let Some(at) = crate::source::find_word(&code, "impl", from) {
        from = at + 4;
        let open = at + code[at..].find('{')?;
        let head = code[at + 4..open].trim();
        let target = head.rsplit(" for ").next().unwrap_or("").trim();
        if target.split_whitespace().next() != Some(ty) {
            continue;
        }
        let close = crate::source::matching(&code, open)?;
        let block = &source[open + 1..close];
        let Some(f) = crate::source::find_fn(block, method) else {
            continue;
        };
        let recv = receiver_name(ty);
        let prefix = &block[f.item_start..f.fn_start];
        let header = &block[f.fn_start..f.header_end];
        let rest = &block[f.header_end..=f.body_close];
        let paren = header.find('(')?;
        let close_paren = crate::source::matching(header, paren)?;
        let params = &header[paren + 1..close_paren];
        let (first, others) = match params.find(',') {
            Some(c) => (params[..c].trim(), params[c + 1..].trim()),
            None => (params.trim(), ""),
        };
        let first_plain = first.replace(' ', "");
        let first_plain = match first_plain.strip_prefix("&'") {
            Some(r) => format!(
                "&{}",
                r.trim_start_matches(|c: char| c.is_alphanumeric() || c == '_')
            ),
            None => first_plain,
        };
        let receiver = match first_plain.as_str() {
            "&self" | "self:&Self" => Some(format!("{recv}: &{ty}")),
            "&mutself" | "self:&mutSelf" => Some(format!("{recv}: &mut {ty}")),
            "self" | "mutself" | "self:Self" => Some(format!("{recv}: {ty}")),
            _ => None,
        };
        let new_params = match (&receiver, others.is_empty()) {
            (Some(r), true) => r.clone(),
            (Some(r), false) => format!("{r}, {others}"),
            (None, _) => params.to_string(),
        };
        let unit = method_unit(ty, method);
        let new_header = format!(
            "{}({new_params}){}",
            header[..paren].replacen(&format!("fn {method}"), &format!("fn {unit}"), 1),
            &header[close_paren + 1..]
        );
        let item = format!("{prefix}{new_header}{rest}");
        let item = replace_word(&item, "Self", ty);
        let item = replace_word(&item, "self", &recv);
        // Out of the `impl`, an associated const the method uses (`Self::MAX`) becomes a
        // top-level one (`STACK_MAX`), placed before the function.
        let (consts, item) = hoist_assoc_consts(source, ty, item);
        // Out of the `impl` block, one level of indentation goes.
        let before = block[..f.item_start].rsplit('\n').next().unwrap_or("");
        let indent = if before.trim().is_empty() && !before.is_empty() {
            before.len()
        } else {
            item.len() - item.trim_start_matches([' ', '\t']).len()
        };
        let mut out = String::new();
        for (n, line) in item.lines().enumerate() {
            if n > 0 {
                out.push('\n');
            }
            let lead = line.len() - line.trim_start_matches([' ', '\t']).len();
            let cut = if n == 0 && !before.is_empty() {
                0
            } else {
                lead.min(indent)
            };
            out.push_str(&line[cut..]);
        }
        return Some(format!("{consts}{out}"));
    }
    None
}

/// `text` with each whole-word `word` outside strings and comments replaced.
/// The associated consts of `ty` (in its inherent `impl` blocks) that `item` names as
/// `ty::NAME`, renamed `TY_NAME` in `item`, and declared as top-level consts.
fn hoist_assoc_consts(source: &str, ty: &str, mut item: String) -> (String, String) {
    let code = crate::source::mask(source);
    let mut assoc = Vec::new();
    let mut from = 0;
    while let Some(at) = crate::source::find_word(&code, "impl", from) {
        from = at + 4;
        let Some(open) = code[at..].find('{').map(|o| at + o) else {
            break;
        };
        let head = code[at + 4..open].trim();
        if head.contains(" for ") || head.split_whitespace().next() != Some(ty) {
            continue;
        }
        let Some(close) = crate::source::matching(&code, open) else {
            break;
        };
        assoc.extend(rust_consts(&source[open + 1..close]));
    }
    let prefix = crate::native::snake_case(ty).to_uppercase();
    let mut hoisted: Vec<(String, String)> = Vec::new();
    // A const may name another, so this goes round until nothing new is named.
    loop {
        let mut grew = false;
        for (name, text) in &assoc {
            let path = format!("{ty}::{name}");
            let new_name = format!("{prefix}_{name}");
            let named =
                |t: &str| crate::source::find_word(&crate::source::mask(t), &path, 0).is_some();
            if hoisted.iter().any(|(n, _)| *n == new_name)
                || !(named(&item) || hoisted.iter().any(|(_, t)| named(t)))
            {
                continue;
            }
            let decl = replace_word(text, "Self", ty).replacen(
                &format!("const {name}:"),
                &format!("const {new_name}:"),
                1,
            );
            hoisted.push((new_name, decl));
            grew = true;
        }
        if !grew {
            break;
        }
    }
    let mut consts = String::new();
    for (name, _) in &assoc {
        let new_name = format!("{prefix}_{name}");
        let path = format!("{ty}::{name}");
        item = replace_word(&item, &path, &new_name);
        for (_, decl) in hoisted.iter_mut() {
            *decl = replace_word(decl, &path, &new_name);
        }
    }
    for (_, decl) in &hoisted {
        consts.push_str(decl);
        consts.push_str("\n\n");
    }
    (consts, item)
}

pub fn replace_word(text: &str, word: &str, with: &str) -> String {
    let code = crate::source::mask(text);
    let mut out = String::new();
    let mut last = 0;
    while let Some(at) = crate::source::find_word(&code, word, last) {
        out.push_str(&text[last..at]);
        out.push_str(with);
        last = at + word.len();
    }
    out.push_str(&text[last..]);
    out
}

/// How a function's body changes a parameter, as far as its text shows.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Change {
    None,
    /// Elements or fields are assigned, or the list is sorted or reversed in place.
    InPlace,
    /// The list grows or shrinks: it needs a `Vec`.
    Resizes,
}

const RESIZING: &[&str] = &[
    "append", "extend", "insert", "pop", "remove", "clear", "push", "shift", "unshift", "splice",
];
const IN_PLACE: &[&str] = &["sort", "reverse", "fill", "copyWithin"];

/// How `body` changes `name`: a method that mutates, an assignment to an element, a slice or a
/// field, `del name[..]` or `name +=`.
fn change_of(body: &str, name: &str) -> Change {
    let b = body.as_bytes();
    let mut most = Change::None;
    let mut from = 0;
    while let Some(off) = body[from..].find(name) {
        let at = from + off;
        from = at + name.len();
        if at > 0 && (crate::source::is_ident_byte(b[at - 1]) || b[at - 1] == b'.') {
            continue;
        }
        if b.get(from)
            .is_some_and(|c| crate::source::is_ident_byte(*c))
        {
            continue;
        }
        // The place that follows the name: `.field`, `[index]` and `.method(` segments.
        let mut segments: Vec<Segment> = Vec::new();
        let mut i = from;
        loop {
            let rest = body[i..].trim_start();
            let here = body.len() - rest.len();
            if let Some(r) = rest.strip_prefix('.') {
                let word: String = r
                    .chars()
                    .take_while(|c| *c == '_' || c.is_alphanumeric())
                    .collect();
                if word.is_empty() {
                    break;
                }
                i = here + 1 + word.len();
                if body[i..].trim_start().starts_with('(') {
                    segments.push(Segment::Call(word));
                    break;
                }
                segments.push(Segment::Field(word));
            } else if rest.starts_with('[') {
                let Some(close) = matching(body, here) else {
                    break;
                };
                segments.push(Segment::Index(body[here + 1..close].contains(':')));
                i = close + 1;
            } else {
                break;
            }
        }
        let after = body[i..].trim_start();
        let deleted = body[..at].trim_end().ends_with("del");
        let change = match segments.as_slice() {
            [] if after.starts_with("+=") || after.starts_with("*=") => Change::Resizes,
            [] => Change::None,
            [Segment::Call(m)] if RESIZING.contains(&m.as_str()) => Change::Resizes,
            [Segment::Call(m)] if IN_PLACE.contains(&m.as_str()) => Change::InPlace,
            [Segment::Index(slice)] if deleted || (*slice && assigns(after)) => Change::Resizes,
            [Segment::Field(f)] if f == "length" && assigns(after) => Change::Resizes,
            [.., Segment::Call(m)]
                if RESIZING.contains(&m.as_str()) || IN_PLACE.contains(&m.as_str()) =>
            {
                Change::InPlace
            }
            [.., Segment::Call(_)] => Change::None,
            _ if deleted || assigns(after) => Change::InPlace,
            _ => Change::None,
        };
        most = most.max(change);
    }
    most
}

enum Segment {
    Field(String),
    /// An index; true for a slice (`a:b`).
    Index(bool),
    Call(String),
}

/// Whether text that follows a place starts an assignment to it (`=`, `+=`, ..., not `==`).
fn assigns(after: &str) -> bool {
    let b = after.as_bytes();
    match b.first() {
        Some(b'=') => b.get(1) != Some(&b'=') && b.get(1) != Some(&b'>'),
        Some(b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^') => {
            b.get(1) == Some(&b'=') || (b.get(1) == b.first() && b.get(2) == Some(&b'='))
        }
        _ => false,
    }
}

/// Makes each list or struct parameter that the body changes a `&mut` one, whose value after
/// the call is compared too. Where the text is unclear it leans to `&mut`: a parameter that
/// doesn't change only adds an output equal to the input, while a missed change hides one.
fn mark_changed(params: &mut [Param], body: &str) {
    for p in params.iter_mut() {
        let change = change_of(body, &p.name);
        if change == Change::None {
            continue;
        }
        match &p.ty {
            Ty::List {
                elem,
                borrowed: true,
                ..
            } => {
                if change == Change::Resizes {
                    p.ty = Ty::List {
                        elem: elem.clone(),
                        borrowed: false,
                        vec_ref: false,
                    };
                }
                p.mutable = true;
            }
            Ty::Ref(inner) if matches!(**inner, Ty::Struct { .. }) => {
                p.ty = (**inner).clone();
                p.mutable = true;
            }
            _ => {}
        }
    }
}

/// A Python function's body: the lines after its `def` that are indented further.
fn python_body(source: &str, def_at: usize) -> &str {
    let line_start = source[..def_at].rfind('\n').map_or(0, |i| i + 1);
    let indent = def_at - line_start;
    let Some(first_nl) = source[def_at..].find(":\n").map(|i| def_at + i + 2) else {
        return "";
    };
    let mut end = first_nl;
    for line in source[first_nl..].split_inclusive('\n') {
        let ind = line.len() - line.trim_start().len();
        if !line.trim().is_empty() && ind <= indent {
            break;
        }
        end += line.len();
    }
    &source[first_nl..end]
}

/// A Rust item or field without `pub`, `pub(crate)` or `pub(in path)`.
fn without_visibility(s: &str) -> &str {
    let s = s.trim();
    match s.strip_prefix("pub") {
        Some(r) if r.starts_with('(') => r.split_once(')').map_or(s, |(_, r)| r.trim_start()),
        Some(r) if r.starts_with(char::is_whitespace) => r.trim_start(),
        _ => s,
    }
}

/// The type that every part of a union maps to, or the error of its only part. None if they
/// differ or one has no mapping.
fn same_type(parts: &[&String], map: impl Fn(&str) -> Result<Ty>) -> Option<Result<Ty>> {
    if let [only] = parts {
        return Some(map(only.trim()));
    }
    let first = map(parts.first()?.trim()).ok()?;
    parts[1..]
        .iter()
        .all(|p| map(p.trim()).is_ok_and(|t| t == first))
        .then_some(Ok(first))
}

/// The names that a Python or TypeScript file gives to types, with what they stand for:
/// `Name: TypeAlias = "str | None"`, `Name = NewType("Name", str)`, `type Name = string`.
fn type_aliases(lang: &str, source: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let lines: Vec<&str> = source.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        let (name, right) = if lang == "python" {
            let l = line.strip_prefix("type ").unwrap_or(line);
            let Some((left, right)) = l.split_once('=') else {
                continue;
            };
            let name = match left.split_once(':') {
                Some((n, ann)) if ann.trim().ends_with("TypeAlias") => n.trim(),
                Some(_) => continue,
                None => left.trim(),
            };
            let right = right.split('#').next().unwrap_or("").trim();
            let right = match right.split_once("NewType(") {
                Some((_, args)) => args
                    .split_once(',')
                    .map_or("", |(_, t)| t.trim().trim_end_matches(')')),
                None => right,
            };
            (name, right.replace(['"', '\''], ""))
        } else {
            let l = line.strip_prefix("export ").unwrap_or(line);
            let Some((name, right)) = l.strip_prefix("type ").and_then(|l| l.split_once('='))
            else {
                continue;
            };
            let mut right = right.to_string();
            // A union may go on, one `| part` a line.
            for next in &lines[i + 1..] {
                if right.contains(';') || !(right.trim().is_empty() || next.trim().starts_with('|'))
                {
                    break;
                }
                right.push_str(next);
            }
            let right = right.split(';').next().unwrap_or("").trim();
            (
                name.trim(),
                right.trim_start_matches('|').trim().to_string(),
            )
        };
        // An object type is a struct, which `source_structs` reads.
        let object = right.contains(['{', '(']) && !right.starts_with('`');
        if is_ident(name) && !right.is_empty() && !object {
            out.push((name.to_string(), right));
        }
    }
    out
}

/// An annotation with the file's type aliases spelled out. A name that `env` declares stays.
fn expand_aliases(ann: &str, aliases: &[(String, String)], env: &[StructDecl]) -> String {
    let mut ann = ann.to_string();
    for _ in 0..4 {
        let before = ann.clone();
        for (name, right) in aliases {
            if !env.iter().any(|d| d.name == *name) && name != right && uses_name(&ann, name) {
                ann = replace_word(&ann, name, right);
            }
        }
        if ann == before {
            break;
        }
    }
    ann
}

/// The Rattle type for a Python annotation. `arg`: a parameter, which borrows strings and
/// lists.
fn py_ty(ann: &str, arg: bool, env: &[StructDecl]) -> Result<Ty> {
    let a = ann.replace(' ', "").replace(['"', '\''], "");
    if let Some(inner) = a
        .strip_prefix("Optional[")
        .and_then(|r| r.strip_suffix(']'))
    {
        return Ok(Ty::Option(Box::new(py_ty(inner, false, env)?)));
    }
    let parts = split_top(&a, '|');
    if parts.len() > 1 {
        let some: Vec<&String> = parts.iter().filter(|p| p.trim() != "None").collect();
        let optional = some.len() < parts.len();
        if let Some(ty) = same_type(&some, |p| py_ty(p, arg && !optional, env)) {
            return Ok(if optional {
                Ty::Option(Box::new(ty?))
            } else {
                ty?
            });
        }
        bail!("Python type `{a}` has no default mapping; pass --sig (and --types for a class)");
    }
    for prefix in ["tuple[", "Tuple["] {
        if let Some(inner) = a.strip_prefix(prefix).and_then(|r| r.strip_suffix(']')) {
            if let Some(elem) = inner.strip_suffix(",...") {
                return Ok(Ty::List {
                    elem: Box::new(py_ty(elem, false, env)?),
                    borrowed: arg,
                    vec_ref: false,
                });
            }
            let ts = split_top(inner, ',')
                .iter()
                .map(|t| py_ty(t, false, env))
                .collect::<Result<Vec<_>>>()?;
            return Ok(match ts.len() {
                0 => Ty::Unit,
                1 => ts.into_iter().next().unwrap(),
                _ if arg => Ty::Ref(Box::new(Ty::Tuple(ts))),
                _ => Ty::Tuple(ts),
            });
        }
    }
    for prefix in ["list[", "List[", "Sequence["] {
        if let Some(inner) = a.strip_prefix(prefix).and_then(|r| r.strip_suffix(']')) {
            return Ok(Ty::List {
                elem: Box::new(py_ty(inner, false, env)?),
                borrowed: arg,
                vec_ref: false,
            });
        }
    }
    if let Some(d) = env.iter().find(|d| d.name == a) {
        let t = resolve(&d.name, env, 0)?;
        return Ok(if arg { Ty::Ref(Box::new(t)) } else { t });
    }
    Ok(match a.as_str() {
        "int" => Ty::Int(IntKind::I64),
        "bool" => Ty::Bool,
        "float" => Ty::F64,
        "str" => Ty::Str { borrowed: arg },
        "bytes" | "bytearray" => Ty::List {
            elem: Box::new(Ty::Int(IntKind::U8)),
            borrowed: arg,
            vec_ref: false,
        },
        "None" => Ty::Unit,
        other => bail!(
            "Python type `{other}` has no default mapping; pass --sig (and --types for a class)"
        ),
    })
}

/// `@dataclass` classes and `NamedTuple`s, as Rust struct declarations.
fn python_dataclasses(source: &str) -> Vec<StructDecl> {
    let lines: Vec<&str> = source.lines().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim_start();
        let indent = lines[i].len() - line.len();
        let decorated = i > 0 && lines[i - 1].trim_start().starts_with("@dataclass");
        if let Some(rest) = line.strip_prefix("class ") {
            let name: String = rest
                .chars()
                .take_while(|c| *c == '_' || c.is_ascii_alphanumeric())
                .collect();
            let named_tuple = rest.contains("NamedTuple");
            if (decorated || named_tuple) && !name.is_empty() {
                let mut fields = Vec::new();
                let mut j = i + 1;
                while j < lines.len() {
                    let l = lines[j];
                    let t = l.trim_start();
                    if t.is_empty() || t.starts_with('#') || t.starts_with("\"\"\"") {
                        j += 1;
                        continue;
                    }
                    if l.len() - t.len() <= indent {
                        break;
                    }
                    if t.starts_with("def ") || t.starts_with('@') {
                        break;
                    }
                    if let Some((n, ann)) = t.split_once(':') {
                        let n = n.trim();
                        let ann = ann.split('=').next().unwrap_or("").trim();
                        if is_ident(n) && !ann.is_empty() {
                            fields.push((n.to_string(), ann.to_string()));
                        }
                    }
                    j += 1;
                }
                if !fields.is_empty() {
                    out.push((name, fields));
                }
                i = j;
                continue;
            }
        }
        i += 1;
    }
    let enums = python_enums(source);
    // Field annotations are Python: map them now that every class name is known.
    let mut names: Vec<StructDecl> = out
        .iter()
        .map(|(n, _)| StructDecl::new(n, vec![]))
        .collect();
    names.extend(enums.iter().cloned());
    let mut decls: Vec<StructDecl> = out
        .into_iter()
        .filter_map(|(name, fields)| {
            let mut mapped = Vec::new();
            for (n, ann) in fields {
                let t = py_field(&ann, &names)?;
                mapped.push((n, t));
            }
            Some(StructDecl::new(&name, mapped))
        })
        .collect();
    decls.extend(enums);
    decls
}

/// `class Color(Enum):` (or `IntEnum`, `StrEnum`, `Flag`) and its members, as an enum of unit
/// variants named as the members are.
fn python_enums(source: &str) -> Vec<StructDecl> {
    let lines: Vec<&str> = source.lines().collect();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(rest) = line.strip_prefix("class ") else {
            continue;
        };
        let name: String = rest
            .chars()
            .take_while(|c| *c == '_' || c.is_ascii_alphanumeric())
            .collect();
        let bases = rest[name.len()..]
            .trim_start()
            .strip_prefix('(')
            .and_then(|b| b.split(')').next())
            .unwrap_or("");
        let is_enum = bases.split(',').any(|b| {
            matches!(
                b.trim().rsplit('.').next().unwrap_or(""),
                "Enum" | "IntEnum" | "StrEnum" | "Flag" | "IntFlag"
            )
        });
        if !is_enum || name.is_empty() {
            continue;
        }
        let mut variants = Vec::new();
        for l in &lines[i + 1..] {
            let t = l.trim_start();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            if l.len() == t.len() {
                break;
            }
            if t.starts_with("def ") || t.starts_with('@') {
                break;
            }
            if let Some((n, _)) = t.split_once('=') {
                let n = n.trim().split(':').next().unwrap_or("").trim();
                if is_ident(n) && !n.starts_with('_') {
                    variants.push(VariantDecl {
                        name: n.to_string(),
                        fields: vec![],
                        named: false,
                        lit: None,
                    });
                }
            }
        }
        if !variants.is_empty() {
            out.push(StructDecl {
                name,
                fields: vec![],
                variants: Some(variants),
                alias: None,
            });
        }
    }
    out
}

/// A Python field annotation as Rust type text, naming other classes by name.
fn py_field(ann: &str, classes: &[StructDecl]) -> Option<String> {
    let a = ann.replace(' ', "").replace(['"', '\''], "");
    if classes.iter().any(|c| c.name == a) {
        return Some(a);
    }
    if let Some(inner) = a
        .strip_prefix("Optional[")
        .and_then(|r| r.strip_suffix(']'))
        .or_else(|| a.strip_suffix("|None"))
    {
        return Some(format!("Option<{}>", py_field(inner, classes)?));
    }
    for prefix in ["list[", "List[", "Sequence["] {
        if let Some(inner) = a.strip_prefix(prefix).and_then(|r| r.strip_suffix(']')) {
            return Some(format!("Vec<{}>", py_field(inner, classes)?));
        }
    }
    Some(
        match a.as_str() {
            "int" => "i64",
            "bool" => "bool",
            "float" => "f64",
            "str" => "String",
            _ => return None,
        }
        .to_string(),
    )
}

fn infer_ts(
    source: &str,
    function: &str,
    env: &[StructDecl],
    receiver: Option<&str>,
) -> Result<Signature> {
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
    let aliases = type_aliases("typescript", source);
    let spelled = |ann: &str| expand_aliases(ann.trim(), &aliases, env);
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
        let mut ty = ts_ty(&spelled(ann), true, true, env)?;
        if optional {
            ty = Ty::Option(Box::new(ty.owned()));
        }
        params.push(Param::new(pname.trim().trim_end_matches('?'), ty));
    }
    let after = source[close + 1..].trim_start();
    let (ret, rest) = match after.strip_prefix(':') {
        Some(r) => {
            let end = ts_type_end(r);
            (ts_ty(&spelled(&r[..end]), false, false, env)?, &r[end..])
        }
        None => bail!("`{function}` has no return type: add one, or pass --sig"),
    };
    // The body: a block, or an arrow's expression up to the end of its line.
    let rest = rest.trim_start().trim_start_matches("=>").trim_start();
    let body = if rest.starts_with('{') {
        matching(rest, 0).map_or(rest, |close| &rest[..=close])
    } else {
        rest.lines().next().unwrap_or("")
    };
    if let Some(ty) = receiver {
        params.insert(0, Param::new("this", receiver_ty(ty, env)?));
    }
    mark_changed(&mut params, body);
    Ok(method_signature(function, params, ret, receiver))
}

/// Where a return type annotation ends: at the body's `{` or an arrow's `=>`, outside of
/// brackets (`[number, string]` and `{ x: number }` are types).
fn ts_type_end(r: &str) -> usize {
    let mut depth = 0i32;
    let b = r.as_bytes();
    let mut seen = false;
    for (i, &c) in b.iter().enumerate() {
        match c {
            b'[' | b'(' | b'<' => depth += 1,
            b']' | b')' | b'>' if !(c == b'>' && i > 0 && b[i - 1] == b'=') => depth -= 1,
            b'{' if depth == 0 && seen => return i,
            b'=' if depth == 0 && b.get(i + 1) == Some(&b'>') => return i,
            _ => {}
        }
        if !c.is_ascii_whitespace() {
            seen = true;
        }
    }
    r.len()
}

/// `arg`: a borrowed parameter. `narrow`: an input, where a JS number maps to `i32`, since
/// every `i32` is exact as a double and bitwise operators work on 32 bits.
fn ts_ty(ann: &str, arg: bool, narrow: bool, env: &[StructDecl]) -> Result<Ty> {
    let a = ann.replace(' ', "");
    let a = a.strip_prefix("readonly").unwrap_or(&a);
    for suffix in ["|null", "|undefined"] {
        if let Some(inner) = a.strip_suffix(suffix) {
            return Ok(Ty::Option(Box::new(ts_ty(inner, false, narrow, env)?)));
        }
    }
    if let Some(inner) = a.strip_suffix("[]") {
        return Ok(Ty::List {
            elem: Box::new(ts_ty(inner, false, narrow, env)?),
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
            elem: Box::new(ts_ty(inner, false, narrow, env)?),
            borrowed: arg,
            vec_ref: false,
        });
    }
    if let Some(inner) = a.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        let ts = split_top(inner, ',')
            .iter()
            .filter(|t| !t.is_empty())
            .map(|t| ts_ty(t, false, narrow, env))
            .collect::<Result<Vec<_>>>()?;
        return Ok(match ts.len() {
            0 => Ty::Unit,
            1 => ts.into_iter().next().unwrap(),
            _ if arg => Ty::Ref(Box::new(Ty::Tuple(ts))),
            _ => Ty::Tuple(ts),
        });
    }
    if let Some(d) = env.iter().find(|d| d.name == a) {
        let t = resolve(&d.name, env, 0)?;
        return Ok(if arg { Ty::Ref(Box::new(t)) } else { t });
    }
    let parts = split_top(a, '|');
    if parts.len() > 1 {
        let parts: Vec<&String> = parts.iter().filter(|p| !p.trim().is_empty()).collect();
        if let Some(ty) = same_type(&parts, |p| ts_ty(p, arg, narrow, env)) {
            return ty;
        }
    }
    Ok(match a {
        // `1 | 0 | -1` and `${number}px`: any number or string, as far as the port goes.
        n if n.parse::<f64>().is_ok() => ts_ty("number", arg, narrow, env)?,
        t if t.len() > 1 && t.starts_with('`') && t.ends_with('`') => Ty::Str { borrowed: arg },
        // A JS number is a double. Integers are the common case for ports; --sig says otherwise.
        "number" if narrow => Ty::Int(IntKind::I32),
        "number" => Ty::Int(IntKind::I64),
        "bigint" => Ty::Int(IntKind::I64),
        "boolean" => Ty::Bool,
        "string" => Ty::Str { borrowed: arg },
        "void" | "undefined" => Ty::Unit,
        other => bail!(
            "TypeScript type `{other}` has no default mapping; pass --sig (and --types for an interface)"
        ),
    })
}

/// `interface Name { a: T; b: U }` and `type Name = { a: T, b: U }`, as Rust declarations.
/// Numbers in fields are `i32`, as in parameters, so every value is exact in JS.
fn ts_interfaces(source: &str) -> Vec<StructDecl> {
    let code = crate::source::mask(source);
    let mut raw = Vec::new();
    for kw in ["interface", "type"] {
        let mut from = 0;
        while let Some(at) = crate::source::find_word(&code, kw, from) {
            from = at + kw.len();
            let rest = code[from..].trim_start();
            let name: String = rest
                .chars()
                .take_while(|c| *c == '_' || c.is_ascii_alphanumeric())
                .collect();
            let after = rest[name.len()..].trim_start();
            let after = if kw == "type" {
                match after.strip_prefix('=') {
                    Some(a) => a.trim_start(),
                    None => continue,
                }
            } else {
                after
            };
            if name.is_empty() || !after.starts_with('{') {
                continue;
            }
            let open = code.len() - after.len();
            let Some(close) = matching(&code, open) else {
                continue;
            };
            let body = source[open + 1..close].replace([';', '\n'], ",");
            let mut fields = Vec::new();
            for part in split_top(&body, ',') {
                let part = part.trim();
                if let Some((n, t)) = part.split_once(':') {
                    let n = n.trim().trim_start_matches("readonly ").trim();
                    if is_ident(n) {
                        fields.push((n.to_string(), t.trim().to_string()));
                    }
                }
            }
            if !fields.is_empty() {
                raw.push((name, fields));
            }
            from = close;
        }
    }
    raw.extend(ts_classes(source, &code));
    let enums = ts_enums(source, &code);
    let mut names: Vec<String> = raw.iter().map(|(n, _)| n.clone()).collect();
    names.extend(enums.iter().map(|e| e.name.clone()));
    let mut decls: Vec<StructDecl> = raw
        .into_iter()
        .filter_map(|(name, fields)| {
            let mut mapped = Vec::new();
            for (n, t) in fields {
                mapped.push((n, ts_field(&t, &names)?));
            }
            Some(StructDecl::new(&name, mapped))
        })
        .collect();
    decls.extend(enums);
    decls
}

/// TypeScript `enum`s, whose members are unit variants, and string-literal unions
/// (`type Dir = "up" | "down"`), whose variants carry the string as `#[wire("..")]`.
fn ts_enums(source: &str, code: &str) -> Vec<StructDecl> {
    let unit = |name: String, lit: Option<String>| VariantDecl {
        name,
        fields: vec![],
        named: false,
        lit,
    };
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = crate::source::find_word(code, "enum", from) {
        from = at + 4;
        let rest = code[from..].trim_start();
        let name: String = rest
            .chars()
            .take_while(|c| *c == '_' || c.is_ascii_alphanumeric())
            .collect();
        let after = rest[name.len()..].trim_start();
        if name.is_empty() || !after.starts_with('{') {
            continue;
        }
        let open = code.len() - after.len();
        let Some(close) = matching(code, open) else {
            continue;
        };
        let variants: Vec<VariantDecl> = split_top(&code[open + 1..close], ',')
            .iter()
            .map(|m| m.split('=').next().unwrap_or("").trim().to_string())
            .filter(|m| is_ident(m))
            .map(|m| unit(m, None))
            .collect();
        if !variants.is_empty() {
            out.push(StructDecl {
                name,
                fields: vec![],
                variants: Some(variants),
                alias: None,
            });
        }
        from = close;
    }
    let mut from = 0;
    while let Some(at) = crate::source::find_word(code, "type", from) {
        from = at + 4;
        let rest = code[from..].trim_start();
        let name: String = rest
            .chars()
            .take_while(|c| *c == '_' || c.is_ascii_alphanumeric())
            .collect();
        let after = rest[name.len()..].trim_start();
        let Some(value) = after.strip_prefix('=') else {
            continue;
        };
        let start = code.len() - value.len();
        let end = start + value.find([';', '\n']).unwrap_or(value.len());
        // The masked text blanks the strings, so read them from the source.
        let text = source[start..end].trim().trim_start_matches('|').trim();
        let mut variants = Vec::new();
        let mut ok = !text.is_empty();
        for part in text.split('|') {
            let part = part.trim();
            let lit = part
                .strip_prefix('"')
                .and_then(|p| p.strip_suffix('"'))
                .or_else(|| part.strip_prefix('\'').and_then(|p| p.strip_suffix('\'')));
            let Some(lit) = lit else {
                ok = false;
                break;
            };
            let mut vname = camel_case(lit);
            while variants.iter().any(|v: &VariantDecl| v.name == vname) {
                vname.push('_');
            }
            variants.push(unit(vname, Some(lit.to_string())));
        }
        if ok && is_ident(&name) {
            out.push(StructDecl {
                name,
                fields: vec![],
                variants: Some(variants),
                alias: None,
            });
        }
    }
    out
}

/// A string as a variant name: `"up-left"` is `UpLeft`, `"2d"` is `V2d`, `""` is `Empty`.
pub fn camel_case(lit: &str) -> String {
    let mut out = String::new();
    let mut upper = true;
    for c in lit.chars() {
        if c.is_ascii_alphanumeric() {
            if upper {
                out.push(c.to_ascii_uppercase());
            } else {
                out.push(c);
            }
            upper = false;
        } else {
            upper = true;
        }
    }
    if out.is_empty() {
        return "Empty".into();
    }
    if out.starts_with(|c: char| c.is_ascii_digit()) {
        out.insert(0, 'V');
    }
    out
}

/// The fields of TypeScript classes: typed member declarations (`w: number;`, `readonly h =
/// ..` is skipped for want of a type) and constructor parameter properties
/// (`constructor(public w: number)`).
fn ts_classes(source: &str, code: &str) -> Vec<(String, Vec<(String, String)>)> {
    const MODIFIERS: &[&str] = &["public", "private", "protected", "readonly", "declare"];
    let strip = |mut t: &str| -> (String, bool) {
        let mut modified = false;
        loop {
            let before = t;
            for m in MODIFIERS {
                if let Some(r) = t.strip_prefix(m)
                    && r.starts_with(char::is_whitespace)
                {
                    t = r.trim_start();
                    modified = true;
                }
            }
            if t == before {
                return (t.to_string(), modified);
            }
        }
    };
    let field = |decl: &str| -> Option<(String, String)> {
        let decl = decl.split('=').next()?.trim();
        let (n, t) = decl.split_once(':')?;
        let n = n.trim().trim_end_matches(['?', '!']);
        (is_ident(n) && !t.trim().is_empty()).then(|| (n.to_string(), t.trim().to_string()))
    };
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = crate::source::find_word(code, "class", from) {
        from = at + 5;
        let rest = code[from..].trim_start();
        let name: String = rest
            .chars()
            .take_while(|c| *c == '_' || c.is_ascii_alphanumeric())
            .collect();
        let Some(open) = code[from..].find('{').map(|o| from + o) else {
            break;
        };
        let Some(close) = crate::source::matching(code, open) else {
            break;
        };
        let mut fields = Vec::new();
        // Walk the members at depth 1, skipping method bodies.
        let b = code.as_bytes();
        let mut start = open + 1;
        let mut i = open + 1;
        while i < close {
            match b[i] {
                b'{' => {
                    let member = source[start..i].trim();
                    let (member, _) = strip(member);
                    if let Some(params) = member.strip_prefix("constructor") {
                        let params = params.trim();
                        let inner = params
                            .strip_prefix('(')
                            .and_then(|p| p.rfind(')').map(|e| &p[..e]))
                            .unwrap_or("");
                        for part in split_top(inner, ',') {
                            let (decl, modified) = strip(part.trim());
                            if modified && let Some(f) = field(&decl) {
                                fields.push(f);
                            }
                        }
                    }
                    i = crate::source::matching(code, i).unwrap_or(close);
                    start = i + 1;
                }
                b';' | b'\n' => {
                    let member = source[start..i].trim();
                    let (decl, _) = strip(member);
                    let head = decl.split(['=', ':']).next().unwrap_or("");
                    if !decl.starts_with("static")
                        && !head.contains('(')
                        && !decl.is_empty()
                        && let Some(f) = field(&decl)
                    {
                        fields.push(f);
                    }
                    start = i + 1;
                }
                _ => {}
            }
            i += 1;
        }
        if !name.is_empty() && !fields.is_empty() {
            out.push((name, fields));
        }
        from = close;
    }
    out
}

fn ts_field(t: &str, names: &[String]) -> Option<String> {
    let a = t.replace(' ', "");
    if names.contains(&a) {
        return Some(a);
    }
    for suffix in ["|null", "|undefined"] {
        if let Some(inner) = a.strip_suffix(suffix) {
            return Some(format!("Option<{}>", ts_field(inner, names)?));
        }
    }
    if let Some(inner) = a.strip_suffix("[]") {
        return Some(format!("Vec<{}>", ts_field(inner, names)?));
    }
    Some(
        match a.as_str() {
            "number" => "i32",
            "bigint" => "i64",
            "boolean" => "bool",
            "string" => "String",
            _ => return None,
        }
        .to_string(),
    )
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
        assert!(s.unwrap().vars().is_empty());
        let s = Signature::parse("fn first<'a>(x: &'a str) -> String").unwrap();
        assert_eq!(s.to_string(), "fn first(x: &str) -> String");
        let s = Signature::parse(
            "fn max(x: u8, y: u8) -> u8\n    ensures { result ≡ specs.larger x y }",
        )
        .unwrap();
        assert_eq!(s.ret, Ty::Int(IntKind::U8));
        let s = Signature::parse("fn first(x: &'a str) -> String").unwrap();
        assert_eq!(s.params[0].ty, Ty::Str { borrowed: true });
    }

    #[test]
    fn new_types_round_trip_as_text() {
        for text in [
            "fn f(c: char, t: (u8, String), a: [i16; 3]) -> Result<(bool, char), String>",
            "fn g(p: &(u8, u8), xs: &[u8; 4]) -> Option<[u8; 2]>",
            "fn h(v: &mut Vec<u32>, s: &mut [i8], n: &mut String) -> usize",
            "fn k(r: Result<u8, ()>) -> ()",
        ] {
            let s = Signature::parse(text).unwrap();
            let text = text.trim_end_matches(" -> ()");
            assert_eq!(s.to_string(), text);
        }
    }

    #[test]
    fn mutable_params_join_the_output() {
        let s = Signature::parse("fn push_twice(v: &mut Vec<u8>, x: u8)").unwrap();
        assert!(s.params[0].mutable);
        assert_eq!(s.clause_args(), vec!["v.old", "x"]);
        assert_eq!(s.out_ty().to_string(), "((), Vec<u8>)");
        let s = Signature::parse("fn sort(xs: &mut [i32]) -> bool").unwrap();
        assert_eq!(s.out_ty().to_string(), "(bool, Vec<i32>)");
        assert!(Signature::parse("fn f(x: &mut &str)").is_err());
    }

    #[test]
    fn structs_resolve_from_declarations() {
        let env = parse_structs(
            "#[derive(Clone)]\npub struct Point { pub x: i32, /* y */ pub y: i32 }\nstruct Seg { a: Point, b: Point, tag: Option<String> }\nstruct Wrap(u8);",
        );
        assert_eq!(env.len(), 2);
        let s = Signature::parse_with("fn len(s: &Seg) -> Point", &env).unwrap();
        assert!(matches!(&s.params[0].ty, Ty::Ref(t) if matches!(**t, Ty::Struct { .. })));
        assert_eq!(
            s.struct_decls(),
            vec![
                "struct Point { x: i32, y: i32 }",
                "struct Seg { a: Point, b: Point, tag: Option<String> }"
            ]
        );
        assert_eq!(s.params[0].ty.antt(), "Seg");
        let err = Signature::parse("fn f(p: Point) -> u8").unwrap_err();
        assert!(format!("{err:#}").contains("--types"));
    }

    #[test]
    fn infers_python() {
        let src = "def clamp(x: int, lo: int, hi: int) -> int:\n    return max(lo, min(x, hi))\n";
        let s = infer("python", src, "clamp", &[]).unwrap().sig;
        assert_eq!(s.to_string(), "fn clamp(x: i64, lo: i64, hi: i64) -> i64");
        let src = "def pick(xs: list[int], k: str | None = None) -> Optional[str]:\n    pass\n";
        let s = infer("python", src, "pick", &[]).unwrap().sig;
        assert_eq!(
            s.to_string(),
            "fn pick(xs: &[i64], k: Option<String>) -> Option<String>"
        );
        let src = "from dataclasses import dataclass\n\n@dataclass\nclass Point:\n    x: int\n    y: int = 0\n\ndef swap(p: Point, q: tuple[int, str]) -> tuple[Point, bool]:\n    pass\n";
        let i = infer("python", src, "swap", &[]).unwrap();
        assert_eq!(
            i.sig.to_string(),
            "fn swap(p: &Point, q: &(i64, String)) -> (Point, bool)"
        );
        assert_eq!(i.types, vec!["struct Point { x: i64, y: i64 }"]);
    }

    #[test]
    fn infers_typescript() {
        let src = "export function hasAt(text: string): boolean { return text.includes('@'); }";
        let s = infer("typescript", src, "hasAt", &[]).unwrap().sig;
        assert_eq!(s.to_string(), "fn hasAt(text: &str) -> bool");
        let src = "interface Box2 { w: number; h: number }\nexport function area(b: Box2): [number, boolean] { return [b.w * b.h, true]; }";
        let i = infer("typescript", src, "area", &[]).unwrap();
        assert_eq!(i.sig.to_string(), "fn area(b: &Box2) -> (i64, bool)");
        assert_eq!(i.types, vec!["struct Box2 { w: i32, h: i32 }"]);
    }

    #[test]
    fn infers_mut_from_changes() {
        let src = "def push_sorted(xs: list[int], x: int) -> None:\n    xs.append(x)\n    xs.sort()\n\ndef total(xs: list[int]) -> int:\n    return sum(xs)\n";
        let s = infer("python", src, "push_sorted", &[]).unwrap().sig;
        assert_eq!(s.to_string(), "fn push_sorted(xs: &mut Vec<i64>, x: i64)");
        // The next function's body isn't this one's.
        let s = infer("python", src, "total", &[]).unwrap().sig;
        assert_eq!(s.to_string(), "fn total(xs: &[i64]) -> i64");
        let src = "export function fill(xs: number[], v: number): void {\n  for (let i = 0; i < xs.length; i++) xs[i] = v;\n}\nexport function same(xs: number[], v: number): boolean { return xs[0] == v; }";
        let s = infer("typescript", src, "fill", &[]).unwrap().sig;
        assert_eq!(s.to_string(), "fn fill(xs: &mut [i32], v: i32)");
        let s = infer("typescript", src, "same", &[]).unwrap().sig;
        assert_eq!(s.to_string(), "fn same(xs: &[i32], v: i32) -> bool");
        let src = "interface P { x: number }\nexport function bump(p: P): void { p.x += 1; }";
        let s = infer("typescript", src, "bump", &[]).unwrap().sig;
        assert_eq!(s.to_string(), "fn bump(p: &mut P)");
        assert_eq!(change_of("del xs[0]", "xs"), Change::Resizes);
        assert_eq!(change_of("xs[1:2] = []", "xs"), Change::Resizes);
        assert_eq!(change_of("ys = xs[0] == 1", "xs"), Change::None);
        assert_eq!(change_of("n = len(xs) + nxs.pop()", "xs"), Change::None);
    }

    #[test]
    fn infers_methods() {
        let py = "from dataclasses import dataclass\n\n@dataclass\nclass Counter:\n    count: int\n\n    def bump(self, by: int) -> int:\n        self.count += by\n        return self.count\n\n    def peek(self) -> int:\n        return self.count\n\n    @staticmethod\n    def zero() -> int:\n        return 0\n";
        let s = infer("python", py, "Counter.bump", &[]).unwrap().sig;
        assert_eq!(
            s.to_string(),
            "fn counter_bump(counter: &mut Counter, by: i64) -> i64"
        );
        let s = infer("python", py, "Counter.peek", &[]).unwrap().sig;
        assert_eq!(s.to_string(), "fn counter_peek(counter: &Counter) -> i64");
        let s = infer("python", py, "Counter.zero", &[]).unwrap().sig;
        assert_eq!(s.to_string(), "fn counter_zero() -> i64");
        assert!(infer("python", py, "Counter.missing", &[]).is_err());

        let ts = "export class Box {\n  constructor(public w: number, private h: number) {}\n  area(): number { return this.w * this.h; }\n  grow(by: number): void { this.w += by; }\n  static unit(): number { return 1; }\n}\n";
        let i = infer("typescript", ts, "Box.area", &[]).unwrap();
        assert_eq!(i.sig.to_string(), "fn box_area(box_: &Box) -> i64");
        assert_eq!(i.types, vec!["struct Box { w: i32, h: i32 }"]);
        let s = infer("typescript", ts, "Box.grow", &[]).unwrap().sig;
        assert_eq!(s.to_string(), "fn box_grow(box_: &mut Box, by: i32)");
        let s = infer("typescript", ts, "Box.unit", &[]).unwrap().sig;
        assert_eq!(s.to_string(), "fn box_unit() -> i64");

        let rs = "struct S { v: Vec<u8> }\nimpl S {\n    pub fn put(&mut self, x: u8) -> usize {\n        self.v.push(x); // self stays\n        Self::len_of(self)\n    }\n    fn len_of(s: &Self) -> usize { s.v.len() }\n}\n";
        let s = infer("rust", rs, "S.put", &[]).unwrap().sig;
        assert_eq!(s.to_string(), "fn s_put(s: &mut S, x: u8) -> usize");
        let item = rust_method_as_fn(rs, "S", "put").unwrap();
        assert!(item.starts_with("pub fn s_put(s: &mut S, x: u8) -> usize {\n    s.v.push(x); // self stays\n    S::len_of(s)\n}"), "{item}");
        let s = infer("rust", rs, "S.len_of", &[]).unwrap().sig;
        assert_eq!(s.to_string(), "fn s_len_of(s: &S) -> usize");
    }

    #[test]
    fn expands_rust_aliases() {
        let src = "pub type Res = Result<usize, Oops>;\ntype Pair = (Res, bool);\n\
                   pub enum Oops { Bad }\nimpl X { type Item = u8; }\n\
                   pub fn f(a: &str) -> Pair { todo!() }\n";
        assert_eq!(
            infer("rust", src, "f", &[]).unwrap().sig.to_string(),
            "fn f(a: &str) -> (Result<usize, Oops>, bool)"
        );
        // An associated type isn't an alias of the file's.
        assert_eq!(rust_aliases(src).len(), 2);
    }

    #[test]
    fn hoists_the_consts_a_method_uses() {
        let src = "const TOP: u8 = 1;\nconst fn twice(x: u8) -> u8 { x * 2 }\n\
                   struct Stack { n: usize }\n\
                   impl Stack {\n    fn cap(&self) -> usize {\n        self.n.min(Self::MAX)\n    }\n}\n\
                   impl Stack {\n    const MAX: usize = Self::BASE * 2;\n    const BASE: usize = 4;\n    const UNUSED: u8 = 0;\n}\n\
                   impl Default for Stack { fn default() -> Self { Stack { n: 0 } } }\n";
        let item = rust_method_as_fn(src, "Stack", "cap").unwrap();
        assert!(
            item.contains("const STACK_MAX: usize = STACK_BASE * 2;"),
            "{item}"
        );
        assert!(item.contains("const STACK_BASE: usize = 4;"), "{item}");
        assert!(!item.contains("UNUSED"), "{item}");
        assert!(item.contains("stack.n.min(STACK_MAX)"), "{item}");
        // Top-level consts, not `const fn`s or a block's own.
        let names: Vec<String> = rust_consts(src).into_iter().map(|c| c.0).collect();
        assert_eq!(names, vec!["TOP"]);
        // `u8::MAX` isn't a use of a const named MAX, and `x.len` isn't one of `len`.
        let code = crate::source::mask("u8::MAX + x.len + LEN");
        assert!(!uses_name(&code, "MAX"));
        assert!(!uses_name(&code, "len"));
        assert!(uses_name(&code, "LEN"));
    }

    #[test]
    fn reads_enums() {
        let py = "from enum import Enum\n\nclass Light(Enum):\n    RED = 1\n    GREEN = 2\n\n    def label(self):\n        return 'x'\n\ndef go(l: Light) -> Light:\n    return l\n";
        let i = infer("python", py, "go", &[]).unwrap();
        assert_eq!(i.sig.to_string(), "fn go(l: &Light) -> Light");
        assert_eq!(i.types, vec!["enum Light { RED, GREEN }"]);
        let ts = "export type Dir = \"up\" | 'down-left';\nexport enum Speed { Slow, Fast = 10 }\nexport function f(d: Dir, s: Speed): Dir { return d; }";
        let i = infer("typescript", ts, "f", &[]).unwrap();
        assert_eq!(i.sig.to_string(), "fn f(d: &Dir, s: &Speed) -> Dir");
        assert_eq!(
            i.types,
            vec![
                "enum Dir { #[wire(\"up\")] Up, #[wire(\"down-left\")] DownLeft }",
                "enum Speed { Slow, Fast }"
            ]
        );
        let rs =
            "enum Op { Push(i64), Pop, Jump { to: usize } }\nfn step(o: Op) -> Option<Op> { None }";
        let i = infer("rust", rs, "step", &[]).unwrap();
        assert_eq!(
            i.types,
            vec!["enum Op { Push(i64), Pop, Jump { to: usize } }"]
        );
        // A generic enum isn't read; its uses then need --types.
        assert!(parse_structs("enum E<T> { A(T) }").is_empty());
    }

    #[test]
    fn antt_views() {
        assert_eq!(parse_ty("&[u32]").unwrap().antt(), "List ℕ");
        assert_eq!(parse_ty("Option<i32>").unwrap().antt(), "Option ℤ");
        assert_eq!(parse_ty("Vec<Vec<u8>>").unwrap().antt(), "List (List ℕ)");
        assert_eq!(parse_ty("(u8, Vec<i8>)").unwrap().antt(), "ℕ × (List ℤ)");
        assert_eq!(
            parse_ty("Result<char, String>").unwrap().antt(),
            "Result ℕ (List ℕ)"
        );
        assert_eq!(parse_ty("[bool; 4]").unwrap().antt(), "List Bool");
    }
}
