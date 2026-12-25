//! C and Go originals: reading a function's signature from its source, and a harness in the
//! original's own language that includes or copies the original, speaks the wire format
//! (`crate::wire`) and calls the function.
//!
//! Both harnesses read the function's own prototype again when they are built, so that they
//! declare the original's exact types (`int` or `int32_t`, `int` or `int64`) whatever
//! signature the unit was given.

use crate::sig::{IntKind, Signature, Ty};
use anyhow::{Context, Result, bail};
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

// ---------------------------------------------------------------------------------------------
// Shared

const RUST_KEYWORDS: &[&str] = &[
    "as", "break", "const", "continue", "crate", "else", "enum", "extern", "false", "fn", "for",
    "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return",
    "self", "Self", "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where",
    "while", "async", "await", "dyn", "box", "yield", "result",
];

pub fn rust_name(name: &str) -> String {
    if RUST_KEYWORDS.contains(&name) {
        format!("{name}_")
    } else {
        name.to_string()
    }
}

/// `ParseURL` → `parse_url`, `clampValue` → `clamp_value`.
pub fn snake_case(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if c.is_uppercase() {
            let prev_lower =
                i > 0 && (chars[i - 1].is_lowercase() || chars[i - 1].is_ascii_digit());
            let next_lower = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
            let prev_upper = i > 0 && chars[i - 1].is_uppercase();
            if i > 0 && (prev_lower || (prev_upper && next_lower)) && !out.ends_with('_') {
                out.push('_');
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    rust_name(&out)
}

/// The source with `//` and `/* */` comments blanked out, keeping offsets.
fn without_comments(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = b.to_vec();
    let mut i = 0;
    let mut quote: Option<u8> = None;
    while i < b.len() {
        if let Some(q) = quote {
            if b[i] == b'\\' {
                i += 2;
                continue;
            }
            if b[i] == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b[i] == b'"' || b[i] == b'\'' || b[i] == b'`' {
            quote = Some(b[i]);
            i += 1;
        } else if b[i] == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                out[i] = b' ';
                i += 1;
            }
        } else if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
            while i < b.len() && !(b[i] == b'*' && b.get(i + 1) == Some(&b'/')) {
                if b[i] != b'\n' {
                    out[i] = b' ';
                }
                i += 1;
            }
            if i < b.len() {
                out[i] = b' ';
                out[i + 1] = b' ';
                i += 2;
            }
        } else {
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| src.to_string())
}

fn matching_paren(s: &str, open: usize) -> Option<usize> {
    let mut depth = 0;
    for (i, c) in s[open..].char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open + i);
                }
            }
            _ => {}
        }
    }
    None
}

fn split_top(s: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0;
    let mut cur = String::new();
    for c in s.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(cur.trim().to_string());
                cur.clear();
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    if !cur.trim().is_empty() {
        parts.push(cur.trim().to_string());
    }
    parts
}

fn is_ident(s: &str) -> bool {
    s.chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_')
        && s.chars().all(|c| c.is_alphanumeric() || c == '_')
}

/// Where `name(` starts as a whole word in `code`, at or after `from`.
fn find_call(code: &str, name: &str, from: usize) -> Option<usize> {
    let mut at = from;
    while let Some(off) = code[at..].find(name) {
        let start = at + off;
        let end = start + name.len();
        let before_ok = start == 0 || {
            let c = code[..start].chars().next_back().unwrap();
            !(c.is_alphanumeric() || c == '_')
        };
        let rest = code[end..].trim_start();
        if before_ok && rest.starts_with('(') {
            return Some(start);
        }
        at = end;
    }
    None
}

pub fn run_compiler(cmd: &mut Command, what: &str) -> Result<()> {
    let out = cmd.output().with_context(|| format!("running {what}"))?;
    if !out.status.success() {
        bail!(
            "{what} couldn't build the harness:\n{}",
            crate::runner::tail(
                &format!(
                    "{}{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                ),
                40
            )
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// C

/// One parameter of a C prototype.
#[derive(Clone, Debug, PartialEq)]
pub struct CParam {
    /// The type without its name, as written: `const int32_t *`.
    pub ty: String,
    pub name: String,
}

impl CProto {
    /// The integer type of the last parameter if that is where the function says how long the buffer is that
    /// it returns: `unsigned char *pack(.., size_t *len)`.
    fn buffer_len(&self) -> Option<String> {
        let last = self.params.last()?;
        let returns = self.ret.matches('*').count() == 1 && c_scalar(&c_base(&self.ret)).is_ok();
        let counts = last.pointers() == 1 && !last.is_const() && c_int(&last.base()).is_some();
        (returns && counts && c_base(&self.ret) != "char").then(|| last.base())
    }
}

impl CParam {
    fn pointers(&self) -> usize {
        self.ty.matches('*').count()
    }

    fn is_const(&self) -> bool {
        self.ty.split_whitespace().any(|w| w == "const")
    }

    /// The type with `const` and pointers taken off: `int32_t`.
    fn base(&self) -> String {
        c_base(&self.ty)
    }
}

fn c_base(ty: &str) -> String {
    ty.replace('*', " ")
        .split_whitespace()
        .filter(|w| {
            !matches!(
                *w,
                "const" | "volatile" | "restrict" | "static" | "inline" | "extern" | "register"
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A C function's return type and parameters.
#[derive(Clone, Debug)]
pub struct CProto {
    pub ret: String,
    pub params: Vec<CParam>,
    /// The file's structs.
    pub structs: Vec<CStruct>,
}

/// A C struct of the file: how C spells it, its Rattle name, and its fields' C names and
/// types.
#[derive(Clone, Debug, PartialEq)]
pub struct CStruct {
    /// `struct point`, and a typedef's name, `Point`.
    pub c: Vec<String>,
    pub rust: String,
    pub fields: Vec<(String, String)>,
}

/// The struct of `structs` that the C type `base` (from `c_base`) names.
fn c_struct<'a>(structs: &'a [CStruct], base: &str) -> Option<&'a CStruct> {
    structs.iter().find(|st| st.c.iter().any(|c| c == base))
}

/// The struct of `structs` with Rattle name `rust`.
fn c_struct_named<'a>(structs: &'a [CStruct], rust: &str) -> Result<&'a CStruct> {
    structs
        .iter()
        .find(|st| st.rust == rust)
        .with_context(|| format!("no C struct for `{rust}`"))
}

/// `struct NAME { .. };` and `typedef struct [TAG] { .. } NAME;` in C source. Fields are
/// `TYPE a, b;` lines without pointers, arrays or bit fields.
pub fn c_structs(source: &str) -> Vec<CStruct> {
    let code = without_comments(source);
    let mut out: Vec<CStruct> = Vec::new();
    let mut from = 0;
    while let Some(at) = crate::source::find_word(&code, "struct", from) {
        from = at + 6;
        let rest = &code[from..];
        let tag: String = rest
            .trim_start()
            .chars()
            .take_while(|c| *c == '_' || c.is_ascii_alphanumeric())
            .collect();
        let after_tag = rest.trim_start()[tag.len()..].trim_start();
        if !after_tag.starts_with('{') {
            continue;
        }
        let open = code.len() - after_tag.len();
        let Some(close) = matching_paren(&code, open) else {
            continue;
        };
        from = close;
        let typedef = code[..at].trim_end().ends_with("typedef");
        let alias: String = if typedef {
            code[close + 1..]
                .trim_start()
                .chars()
                .take_while(|c| *c == '_' || c.is_ascii_alphanumeric())
                .collect()
        } else {
            String::new()
        };
        let mut c = Vec::new();
        if !tag.is_empty() {
            c.push(format!("struct {tag}"));
        }
        if !alias.is_empty() {
            c.push(alias.clone());
        }
        let Some(name) = [&alias, &tag].into_iter().find(|n| !n.is_empty()) else {
            continue;
        };
        let name = name.strip_suffix("_t").unwrap_or(name);
        let mut fields = Vec::new();
        let mut plain = true;
        for decl in code[open + 1..close].split(';') {
            let decl = decl.trim();
            if decl.is_empty() {
                continue;
            }
            if decl.contains(['*', '[', ':', '(', '{']) {
                plain = false;
                break;
            }
            let items = split_top(decl);
            let first: Vec<&str> = items[0].split_whitespace().collect();
            if first.len() < 2 {
                plain = false;
                break;
            }
            let ty = first[..first.len() - 1].join(" ");
            fields.push((first[first.len() - 1].to_string(), ty.clone()));
            for item in &items[1..] {
                fields.push((item.trim().to_string(), ty.clone()));
            }
        }
        if plain && !fields.is_empty() {
            // A name that would shadow one of Rust's prelude types gets a `T`.
            let mut rust = crate::sig::camel_case(name);
            if matches!(
                rust.as_str(),
                "Box" | "Vec" | "String" | "Option" | "Result" | "Some" | "None" | "Ok" | "Err"
            ) {
                rust.push('T');
            }
            out.push(CStruct { c, rust, fields });
        }
    }
    out
}

/// The Rattle type of a C struct field or by-value parameter: a scalar, or another struct.
fn c_value(base: &str, structs: &[CStruct]) -> Result<String> {
    match c_struct(structs, base) {
        Some(st) => Ok(st.rust.clone()),
        None => c_scalar(base),
    }
}

/// Finds the definition of `name` in C source: the occurrence of `name(...)` followed by `{`.
pub fn c_proto(source: &str, name: &str) -> Result<CProto> {
    let code = without_comments(source);
    let mut from = 0;
    while let Some(start) = find_call(&code, name, from) {
        from = start + name.len();
        let open = start + name.len() + code[start + name.len()..].find('(').unwrap();
        let Some(close) = matching_paren(&code, open) else {
            continue;
        };
        if !code[close + 1..].trim_start().starts_with('{') {
            continue;
        }
        // The return type runs back to the previous `;`, `}`, `)` or preprocessor line.
        let before = &code[..start];
        let cut = before
            .rfind([';', '}', '{', ')'])
            .map(|i| i + 1)
            .unwrap_or(0);
        let mut ret_text = before[cut..].to_string();
        if let Some(nl) = ret_text.rfind("#") {
            if let Some(end) = ret_text[nl..].find('\n') {
                ret_text = ret_text[nl + end..].to_string();
            }
        }
        let ret = ret_text.split_whitespace().collect::<Vec<_>>().join(" ");
        let params_text = code[open + 1..close].trim();
        let mut params = Vec::new();
        if !(params_text.is_empty() || params_text == "void") {
            for (i, p) in split_top(params_text).into_iter().enumerate() {
                let spaced = p.replace('*', " * ").replace("[]", " * ");
                let words: Vec<&str> = spaced.split_whitespace().collect();
                let last = words.last().copied().unwrap_or("");
                let (ty, pname) = if words.len() > 1 && is_ident(last) && !is_c_type_word(last) {
                    (words[..words.len() - 1].join(" "), last.to_string())
                } else {
                    (words.join(" "), format!("a{i}"))
                };
                params.push(CParam {
                    ty: ty.replace(" * ", " *").replace("* ", "*"),
                    name: pname,
                });
            }
        }
        return Ok(CProto {
            ret,
            params,
            structs: c_structs(source),
        });
    }
    bail!("no definition of `{name}(...) {{` in the C source")
}

fn is_c_type_word(w: &str) -> bool {
    matches!(
        w,
        "int"
            | "char"
            | "short"
            | "long"
            | "unsigned"
            | "signed"
            | "double"
            | "float"
            | "void"
            | "bool"
            | "_Bool"
            | "const"
            | "size_t"
    ) || w.ends_with("_t")
}

/// The integer kind of a C type, if it is one.
fn c_int(base: &str) -> Option<IntKind> {
    Some(match base {
        "int8_t" | "signed char" | "char" => IntKind::I8,
        "uint8_t" | "unsigned char" => IntKind::U8,
        "int16_t" | "short" | "short int" | "signed short" => IntKind::I16,
        "uint16_t" | "unsigned short" | "unsigned short int" => IntKind::U16,
        "int32_t" | "int" | "signed" | "signed int" => IntKind::I32,
        "uint32_t" | "unsigned" | "unsigned int" => IntKind::U32,
        "int64_t" | "long" | "long int" | "long long" | "long long int" | "signed long"
        | "signed long long" => IntKind::I64,
        "uint64_t"
        | "unsigned long"
        | "unsigned long int"
        | "unsigned long long"
        | "unsigned long long int" => IntKind::U64,
        "size_t" | "uintptr_t" => IntKind::Usize,
        "ssize_t" | "ptrdiff_t" | "intptr_t" => IntKind::Isize,
        _ => return None,
    })
}

fn c_scalar(base: &str) -> Result<String> {
    if let Some(k) = c_int(base) {
        return Ok(k.name().to_string());
    }
    Ok(match base {
        "bool" | "_Bool" => "bool".into(),
        "double" => "f64".into(),
        "float" => bail!(
            "`float` has no Rattle type here (only f64): wrap the function in one that takes double"
        ),
        other => bail!(
            "`{other}` has no built-in mapping: wrap the function in one with plain integers, double, bool, const char * or (pointer, length) pairs, or pass --sig"
        ),
    })
}

/// The C source to read `name`'s prototype from: the file, or, when that has typedefs or macros
/// that its headers define, what the preprocessor makes of it, with scalar typedefs spelled out
/// in the function's header.
pub fn c_text(path: &Path, source: &str, name: &str) -> String {
    if infer_c(source, name).is_ok() {
        return source.to_string();
    }
    let expanded = || -> Option<String> {
        let out = Command::new(c_compiler())
            .args(["-E", "-P"])
            .arg(path)
            .output()
            .ok()
            .filter(|o| o.status.success())?;
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        let typedefs: std::collections::HashMap<&str, String> = text
            .split(';')
            .filter_map(|item| {
                let words: Vec<&str> = item
                    .trim()
                    .strip_prefix("typedef ")?
                    .split_whitespace()
                    .collect();
                let (alias, of) = words.split_last()?;
                let plain =
                    !of.is_empty() && words.iter().all(|w| is_ident(w)) && of[0] != "struct";
                plain.then(|| (*alias, of.join(" ")))
            })
            .collect();
        let mut from = 0;
        while let Some(start) = find_call(&text, name, from) {
            from = start + name.len();
            let open = from + text[from..].find('(')?;
            let Some(close) = matching_paren(&text, open) else {
                continue;
            };
            if !text[close + 1..].trim_start().starts_with('{') {
                continue;
            }
            let begin = text[..start]
                .rfind([';', '}', '{', ')'])
                .map_or(0, |i| i + 1);
            let mut header = text[begin..=close].to_string();
            // A typedef may name another.
            for _ in 0..8 {
                let next = spell_out(&header, &typedefs);
                if next == header {
                    break;
                }
                header = next;
            }
            return Some(format!("{}{header}{}", &text[..begin], &text[close + 1..]));
        }
        None
    };
    match expanded() {
        // An error about the file as written says more than one about its expansion.
        Some(text) if infer_c(&text, name).is_ok() || c_proto(source, name).is_err() => text,
        _ => source.to_string(),
    }
}

/// `text` with each word that `typedefs` names replaced, but for names that C itself has.
fn spell_out(text: &str, typedefs: &std::collections::HashMap<&str, String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let end = rest
            .find(|c: char| !(c == '_' || c.is_ascii_alphanumeric()))
            .unwrap_or(rest.len());
        if end == 0 {
            out.push(c);
            rest = &rest[c.len_utf8()..];
            continue;
        }
        let word = &rest[..end];
        match typedefs.get(word) {
            Some(of) if c_int(word).is_none() => out.push_str(of),
            _ => out.push_str(word),
        }
        rest = &rest[end..];
    }
    out
}

fn c_compiler() -> &'static str {
    if crate::runners::which("cc").is_some() {
        "cc"
    } else {
        "gcc"
    }
}

/// The Rattle signature of a C function. `const T *p, size_t n` becomes `p: &[T]`, `T *p,
/// size_t n` becomes `p: &mut [T]`, and `const char *s` becomes `s: &str`.
pub fn infer_c(source: &str, name: &str) -> Result<Signature> {
    let proto = c_proto(source, name)?;
    let structs = &proto.structs;
    let mut params = Vec::new();
    let mut i = 0;
    let shown = proto.params.len() - usize::from(proto.buffer_len().is_some());
    while i < shown {
        let p = &proto.params[i];
        let pname = rust_name(&p.name);
        let st = c_struct(structs, &p.base());
        match p.pointers() {
            0 if st.is_some() => params.push(format!("{pname}: &{}", st.unwrap().rust)),
            0 => params.push(format!("{pname}: {}", c_scalar(&p.base())?)),
            // A pointer to one struct: changed through it unless it is const.
            1 if st.is_some() => {
                let rust = &st.unwrap().rust;
                if p.is_const() {
                    params.push(format!("{pname}: &{rust}"));
                } else {
                    params.push(format!("{pname}: &mut {rust}"));
                }
            }
            1 if p.base() == "char" && p.is_const() => params.push(format!("{pname}: &str")),
            1 => {
                let len = proto.params.get(i + 1);
                if !len.is_some_and(|l| l.pointers() == 0 && c_int(&l.base()).is_some()) {
                    bail!(
                        "`{}` is a pointer without a length after it: the harness can pass a (pointer, length) pair or a const char *. Wrap the function, or pass --sig",
                        p.name
                    );
                }
                let elem = c_scalar(&p.base())?;
                if p.is_const() {
                    params.push(format!("{pname}: &[{elem}]"));
                } else {
                    params.push(format!("{pname}: &mut [{elem}]"));
                }
                i += 1;
            }
            _ => bail!(
                "`{}` is a pointer to a pointer, which the harness can't pass: wrap the function",
                p.name
            ),
        }
        i += 1;
    }
    let ret_base = c_base(&proto.ret);
    let ret = if proto.ret.contains('*') {
        if ret_base == "char" {
            " -> String".to_string()
        } else if proto.buffer_len().is_some() {
            format!(" -> Option<Vec<{}>>", c_scalar(&ret_base)?)
        } else {
            bail!(
                "`{name}` returns a pointer, and the harness can't tell to how much: give it a last parameter for the length, such as `size_t *len`, or wrap it"
            )
        }
    } else if ret_base == "void" {
        String::new()
    } else {
        format!(" -> {}", c_value(&ret_base, structs)?)
    };
    // The structs as Rust declarations, fields in the same order.
    let mut env = Vec::new();
    for st in structs {
        let mut fs = Vec::new();
        for (f, t) in &st.fields {
            match c_value(&c_base(t), structs) {
                Ok(rt) => fs.push((rust_name(f), rt)),
                Err(_) => break,
            }
        }
        if fs.len() == st.fields.len() {
            env.push(crate::sig::StructDecl::new(&st.rust, fs));
        }
    }
    Signature::parse_with(
        &format!("fn {}({}){ret}", rust_name(name), params.join(", ")),
        &env,
    )
}

/// Each case in a process of its own, whose error output becomes a note: a sanitizer says a thing only once
/// in a process.
const C_WATCH: &str = r#"
#include <unistd.h>
#include <sys/wait.h>
#include <sys/resource.h>
void ra_cover_start(void);
void ra_cover_on(int on);
int ra_cover_next(uint32_t *k, char *text, size_t size);
/* Without what a sanitizer does at each fork for programs with threads, which takes most of the time. */
#if defined(__GLIBC_PREREQ)
#if __GLIBC_PREREQ(2, 34)
#define fork _Fork
#endif
#endif
static int ra_child = 0;
static int ra_done(void) { if (ra_child) { fflush(stdout); _exit(0); } return 0; }
static int ra_parent(unsigned long long id) {
    int fd[2]; if (pipe(fd)) return 0;
    ra_cover_start(); fflush(stdout); pid_t pid = fork();
    if (pid == 0) {
        struct rlimit cpu = { 20, 20 }; setrlimit(RLIMIT_CPU, &cpu);
        close(fd[0]); dup2(fd[1], 2); close(fd[1]); ra_child = 1; ra_cover_on(1); return 0;
    }
    close(fd[1]); static char said[65536]; size_t n = 0; char more[4096]; ssize_t got;
    while ((got = read(fd[0], more, sizeof more)) > 0)
        for (ssize_t k = 0; k < got && n < sizeof said; k++) said[n++] = more[k];
    close(fd[0]); int status = 0; waitpid(pid, &status, 0);
    if (n) { printf("%llu\tnote\t", id); ra_put_hex("stderr|", 7); ra_put_hex(said, n); printf("\n"); }
    char block[64]; uint32_t k = 0; int len;
    printf("%llu\tnote\t", id); ra_put_hex("reach|", 6);
    while ((len = ra_cover_next(&k, block, sizeof block)) > 0) ra_put_hex(block, (size_t)len);
    printf("\n");
    if (!WIFEXITED(status) || WEXITSTATUS(status)) ra_fail(id, "err", "it died in the watched build");
    fflush(stdout); return 1;
}
"#;

const C_RUNTIME: &str = r#"
typedef struct { const char *s; size_t i; int bad; } ra_in;
static char ra_peek(ra_in *p) { return p->s[p->i]; }
static void ra_expect(ra_in *p, char c) { if (p->s[p->i] == c) p->i++; else p->bad = 1; }
static int ra_hexv(char c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    return -1;
}
static unsigned long long ra_u(ra_in *p) {
    unsigned long long n = 0; size_t st = p->i;
    while (p->s[p->i] >= '0' && p->s[p->i] <= '9') { n = n * 10 + (unsigned long long)(p->s[p->i] - '0'); p->i++; }
    if (p->i == st) p->bad = 1;
    return n;
}
static long long ra_i(ra_in *p) {
    if (ra_peek(p) == '-') { p->i++; unsigned long long m = ra_u(p); return (long long)(0ULL - m); }
    return (long long)ra_u(p);
}
static bool ra_b(ra_in *p) { char c = ra_peek(p); p->i++; if (c == 't') return true; if (c != 'f') p->bad = 1; return false; }
static double ra_f(ra_in *p) {
    ra_expect(p, 'd'); uint64_t b = 0;
    for (int k = 0; k < 16; k++) { int h = ra_hexv(ra_peek(p)); if (h < 0) { p->bad = 1; break; } b = b * 16 + (uint64_t)h; p->i++; }
    double d; memcpy(&d, &b, 8); return d;
}
/* A string, NUL-terminated. *nul is set if it holds a NUL byte, which a C string can't. */
static char *ra_s(ra_in *p, int *nul) {
    ra_expect(p, 'x'); size_t st = p->i;
    while (ra_hexv(ra_peek(p)) >= 0) p->i++;
    size_t n = (p->i - st) / 2; char *b = malloc(n + 1);
    for (size_t k = 0; k < n; k++) { b[k] = (char)(ra_hexv(p->s[st + 2 * k]) * 16 + ra_hexv(p->s[st + 2 * k + 1])); if (b[k] == 0) *nul = 1; }
    b[n] = 0; return b;
}
static void ra_put_hex(const char *s, size_t n) { for (size_t k = 0; k < n; k++) printf("%02x", (unsigned char)s[k]); }
static void ra_put_f(double d) { uint64_t b; memcpy(&b, &d, 8); printf("d%016llx", (unsigned long long)b); }
static void ra_put_s(const char *s) { putchar('x'); ra_put_hex(s, strlen(s)); }
static void ra_fail(unsigned long long id, const char *status, const char *msg) {
    printf("%llu\t%s\t", id, status); ra_put_hex(msg, strlen(msg)); printf("\n"); fflush(stdout);
}
"#;

fn c_read(ty: &Ty, c_base: &str) -> Result<String> {
    Ok(match ty {
        Ty::Int(k) if k.signed() => format!("({c_base})ra_i(&p)"),
        Ty::Int(_) => format!("({c_base})ra_u(&p)"),
        Ty::Bool => "ra_b(&p)".into(),
        Ty::F64 => "ra_f(&p)".into(),
        other => bail!("the C harness can't pass a `{other}` here"),
    })
}

/// C statements that read a value of `ty` into the lvalue `into`, whose C type is `c_base`.
fn c_read_into(ty: &Ty, into: &str, base: &str, structs: &[CStruct]) -> Result<String> {
    Ok(match ty {
        Ty::Struct { name, fields, .. } => {
            let st = c_struct_named(structs, name)?;
            let mut out = String::from("ra_expect(&p, '{'); ");
            for (k, ((_, fty), (cname, cty))) in fields.iter().zip(&st.fields).enumerate() {
                if k > 0 {
                    out.push_str("ra_expect(&p, ','); ");
                }
                out.push_str(&c_read_into(
                    fty,
                    &format!("{into}.{cname}"),
                    &c_base(cty),
                    structs,
                )?);
            }
            out.push_str("ra_expect(&p, '}'); ");
            out
        }
        Ty::Ref(inner) => c_read_into(inner, into, base, structs)?,
        other => format!("{into} = {}; ", c_read(other, base)?),
    })
}

fn c_put(ty: &Ty, expr: &str, structs: &[CStruct]) -> Result<String> {
    Ok(match ty {
        Ty::Struct { name, fields, .. } => {
            let st = c_struct_named(structs, name)?;
            let mut out = String::from("putchar('{'); ");
            for (k, ((_, fty), (cname, _))) in fields.iter().zip(&st.fields).enumerate() {
                if k > 0 {
                    out.push_str("putchar(','); ");
                }
                out.push_str(&c_put(fty, &format!("({expr}).{cname}"), structs)?);
                out.push(' ');
            }
            out.push_str("putchar('}');");
            out
        }
        Ty::Ref(inner) => c_put(inner, expr, structs)?,
        Ty::Int(k) if k.signed() => format!("printf(\"%lld\", (long long)({expr}));"),
        Ty::Int(_) => format!("printf(\"%llu\", (unsigned long long)({expr}));"),
        Ty::Bool => format!("putchar(({expr}) ? 't' : 'f');"),
        Ty::F64 => format!("ra_put_f({expr});"),
        Ty::Str { .. } => {
            format!("if (({expr}) == NULL) {{ printf(\"n\"); }} else {{ ra_put_s({expr}); }}")
        }
        Ty::Unit => "putchar('u');".into(),
        other => bail!("the C harness can't print a `{other}`"),
    })
}

/// The C harness for `sig`, which `#include`s the original at `original`.
pub fn c_harness(
    sig: &Signature,
    function: &str,
    proto: &CProto,
    original: &Path,
    watch: bool,
) -> Result<String> {
    let mut s = String::from(
        "/* Generated by rattle-anything: replays cases against a C original. */\n\
         #define _GNU_SOURCE\n#include <stdio.h>\n#include <stdlib.h>\n#include <string.h>\n\
         #include <stdint.h>\n#include <stdbool.h>\n#include <stddef.h>\n\
         #include <sys/types.h>\n",
    );
    let _ = writeln!(
        s,
        "#define main rattle_anything_original_main\n#include \"{}\"\n#undef main",
        original
            .display()
            .to_string()
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
    );
    s.push_str(C_RUNTIME);
    if watch {
        s.push_str(C_WATCH);
    }
    s.push_str("\nint main(void) {\n    printf(\"ready\\n\"); fflush(stdout);\n    char *line = NULL; size_t cap = 0; ssize_t len;\n");
    s.push_str(if watch {
        "    while (!ra_done() && (len = getline(&line, &cap, stdin)) > 0) {\n"
    } else {
        "    while ((len = getline(&line, &cap, stdin)) > 0) {\n"
    });
    s.push_str("        if (line[len - 1] == '\\n') line[--len] = 0;\n        if (len == 0 || line[0] == '#') continue;\n");
    s.push_str("        ra_in p = { line, 0, 0 }; int nul = 0;\n        unsigned long long id = ra_u(&p);\n");
    if watch {
        s.push_str("        if (ra_parent(id)) continue;\n");
    }
    let mut args = Vec::new();
    let mut after = String::new();
    let mut ci = 0;
    for (i, param) in sig.params.iter().enumerate() {
        s.push_str("        ra_expect(&p, '\\t');\n");
        let cp = proto
            .params
            .get(ci)
            .with_context(|| format!("the C function has fewer parameters than `{sig}`"))?;
        match &param.ty {
            Ty::Str { .. } => {
                let _ = writeln!(s, "        char *a{i} = ra_s(&p, &nul);");
                args.push(format!("a{i}"));
                ci += 1;
            }
            Ty::List { elem, .. } | Ty::Array { elem, .. } => {
                let base = cp.base();
                let read = c_read(elem, &base)?;
                let _ = writeln!(
                    s,
                    "        size_t n{i} = 0, c{i} = 8; {base} *a{i} = malloc(c{i} * sizeof({base}));\n        \
                     ra_expect(&p, '[');\n        if (ra_peek(&p) != ']') {{ for (;;) {{ if (n{i} == c{i}) {{ c{i} *= 2; a{i} = realloc(a{i}, c{i} * sizeof({base})); }} \
                     a{i}[n{i}++] = {read}; if (p.bad) break; if (ra_peek(&p) == ',') {{ p.i++; continue; }} break; }} }}\n        ra_expect(&p, ']');"
                );
                if watch {
                    // Exactly as long as the list, so that reading past its end shows.
                    let _ = writeln!(
                        s,
                        "        {{ {base} *exact = malloc(n{i} * sizeof({base})); if (n{i}) memcpy(exact, a{i}, n{i} * sizeof({base})); free(a{i}); a{i} = exact; }}"
                    );
                }
                let len_ty = proto
                    .params
                    .get(ci + 1)
                    .map(|l| l.base())
                    .unwrap_or_else(|| "size_t".into());
                args.push(format!("a{i}"));
                args.push(format!("({len_ty})n{i}"));
                ci += 2;
                if param.mutable {
                    let put = c_put(elem, &format!("a{i}[k]"), &proto.structs)?;
                    let _ = writeln!(
                        after,
                        "            putchar(','); putchar('['); for (size_t k = 0; k < n{i}; k++) {{ if (k) putchar(','); {put} }} putchar(']');\n"
                    );
                }
            }
            Ty::Struct { .. } | Ty::Ref(_) => {
                // A struct, by value or through a pointer to one read in full.
                let base = cp.base();
                let read = c_read_into(&param.ty, &format!("a{i}"), &base, &proto.structs)?;
                let _ = writeln!(s, "        {base} a{i}; {read}");
                args.push(if cp.pointers() == 1 {
                    format!("&a{i}")
                } else {
                    format!("a{i}")
                });
                ci += 1;
                if param.mutable {
                    let put = c_put(&param.ty, &format!("a{i}"), &proto.structs)?;
                    let _ = writeln!(after, "            putchar(','); {put}\n");
                }
            }
            other => {
                let base = cp.base();
                let read = c_read(other, &base)?;
                let _ = writeln!(s, "        {base} a{i} = {read};");
                args.push(format!("a{i}"));
                ci += 1;
            }
        }
    }
    s.push_str("        if (p.bad || p.s[p.i] != 0) { ra_fail(id, \"err\", \"rattle-anything: unreadable case\"); continue; }\n");
    s.push_str("        if (nul) { ra_fail(id, \"range\", \"the input holds a NUL byte, which a C string can't\"); continue; }\n");
    let buffer = match &sig.ret {
        Ty::List { elem, .. } => Some((elem, false)),
        Ty::Option(inner) => match &**inner {
            Ty::List { elem, .. } => Some((elem, true)),
            _ => None,
        },
        _ => None,
    };
    if buffer.is_some() {
        let len = proto.buffer_len().with_context(|| {
            format!("`{function}` doesn't say how long the list is: it needs a last parameter such as `size_t *len`")
        })?;
        let _ = writeln!(s, "        {len} r_len = 0;");
        args.push("&r_len".into());
    }
    let call = format!("{function}({})", args.join(", "));
    let multi = !sig.mutables().is_empty();
    if sig.ret == Ty::Unit {
        let _ = writeln!(s, "        {call};");
        s.push_str("        printf(\"%llu\\tok\\t\", id);\n");
        if multi {
            s.push_str("        putchar('('); putchar('u');\n");
        } else {
            s.push_str("        putchar('u');\n");
        }
    } else {
        let ret_c = if buffer.is_some() {
            format!("{} *", c_base(&proto.ret))
        } else if proto.ret.contains('*') {
            "const char *".to_string()
        } else {
            c_base(&proto.ret)
        };
        let _ = writeln!(s, "        {ret_c} r = {call};");
        if matches!(buffer, Some((_, false))) {
            s.push_str("        if (r == NULL && r_len != 0) { ra_fail(id, \"err\", \"it returned NULL\"); continue; }\n");
        }
        s.push_str("        printf(\"%llu\\tok\\t\", id);\n");
        if multi {
            s.push_str("        putchar('(');\n");
        }
        if matches!(sig.ret, Ty::Str { .. }) {
            s.push_str("        if (r == NULL) { printf(\"\\n\"); fflush(stdout); continue; }\n");
        }
        let put = match buffer {
            Some((elem, may_lack)) => {
                let list = format!(
                    "putchar('['); for (size_t k = 0; k < (size_t)r_len; k++) {{ if (k) putchar(','); {} }} putchar(']');",
                    c_put(elem, "r[k]", &proto.structs)?
                );
                if may_lack {
                    format!("if (r == NULL) putchar('n'); else {{ putchar('s'); {list} }}")
                } else {
                    list
                }
            }
            None => c_put(&sig.ret, "r", &proto.structs)?,
        };
        let _ = writeln!(s, "        {put}");
    }
    s.push_str(&after);
    if multi {
        s.push_str("        putchar(')');\n");
    }
    s.push_str("        printf(\"\\n\"); fflush(stdout);\n    }\n    return 0;\n}\n");
    Ok(s)
}

/// Compiles the C harness for the original at `path` into `dir`.
pub fn build_c(sig: &Signature, function: &str, path: &Path, dir: &Path) -> Result<PathBuf> {
    build_c_with(sig, function, path, dir, false)
}

/// The flags of a build that says when C code does something undefined, most telling first. Only Clang can
/// also tell when an unsigned number wraps around or a conversion cuts one off.
const SANITIZERS: [(&str, &[&str]); 2] = [
    (
        "clang",
        &[
            "-fsanitize=address,undefined,float-cast-overflow,unsigned-integer-overflow,implicit-conversion",
            "-fsanitize-coverage=trace-pc,no-prune",
            // With a later version, objdump names the wrong file for some lines.
            "-gdwarf-4",
        ],
    ),
    (
        "cc",
        &[
            "-fsanitize=address,undefined,float-cast-overflow",
            "-fsanitize-coverage=trace-pc",
            "-gdwarf-4",
        ],
    ),
];

const C_COVER: &str = include_str!("watch/cover.c");

/// The harness built with the sanitizers of a C compiler, and the name of the compiler.
pub fn build_c_watched(
    sig: &Signature,
    function: &str,
    path: &Path,
    dir: &Path,
) -> Result<(PathBuf, &'static str)> {
    let mut why = anyhow::anyhow!("there is no C compiler");
    for (cc, flags) in SANITIZERS {
        if crate::runners::which(cc).is_none() {
            continue;
        }
        let dir = dir.join(cc);
        std::fs::create_dir_all(&dir)?;
        // A compiler can lack the sanitizers' libraries, which shows when it links or when the program starts.
        let (probe, cover) = (dir.join("probe.c"), dir.join("cover.c"));
        std::fs::write(&probe, "int main(void) { return 0; }\n")?;
        std::fs::write(&cover, C_COVER)?;
        let bin = dir.join("probe");
        let hook = run_compiler(
            Command::new(cc)
                .args(["-O1", "-w", "-c", "-o"])
                .arg(dir.join("cover.o"))
                .arg(&cover),
            cc,
        );
        let built = hook.and_then(|()| {
            run_compiler(
                Command::new(cc)
                    .args(flags)
                    .arg("-o")
                    .arg(&bin)
                    .arg(&probe)
                    .arg(dir.join("cover.o")),
                cc,
            )
        });
        let starts = built.and_then(|()| run_compiler(&mut Command::new(&bin), "a sanitizer"));
        match starts.and_then(|()| build_c_with(sig, function, path, &dir, true)) {
            Ok(bin) => return Ok((bin, cc)),
            Err(e) => why = e,
        }
    }
    Err(why)
}

fn build_c_with(
    sig: &Signature,
    function: &str,
    path: &Path,
    dir: &Path,
    watch: bool,
) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let source = std::fs::read_to_string(path)?;
    let proto = c_proto(&c_text(path, &source, function), function)?;
    let main = c_harness(sig, function, &proto, path, watch)?;
    let how = if watch { C_COVER } else { "" };
    let stamp = crate::gate::hash(&format!("{main}\n{source}\n{how}"));
    let bin = dir.join("harness");
    if bin.exists() && std::fs::read_to_string(dir.join("stamp")).is_ok_and(|s| s == stamp) {
        return Ok(bin);
    }
    std::fs::write(dir.join("harness.c"), &main)?;
    let by_name = dir.file_name().unwrap_or_default().to_string_lossy();
    let (cc, sanitize) = SANITIZERS
        .into_iter()
        .find(|(cc, _)| watch && *cc == by_name)
        .unwrap_or((c_compiler(), &[]));
    let build = |more: &[&str]| {
        run_compiler(
            Command::new(cc)
                // Watched, each line keeps code of its own.
                .args([if watch { "-O0" } else { "-O1" }, "-w"])
                .args(sanitize)
                .args(more)
                .arg("-o")
                .arg(&bin)
                .arg(dir.join("harness.c"))
                .args(watch.then(|| dir.join("cover.o")))
                .arg("-lm"),
            cc,
        )
    };
    if let Err(e) = build(&[]) {
        // Other functions of the file may call into the rest of its library. Without them, this
        // one may link.
        let unused: &[&str] = if cfg!(target_os = "macos") {
            &["-Wl,-dead_strip"]
        } else {
            &[
                "-ffunction-sections",
                "-fdata-sections",
                "-Wl,--gc-sections",
            ]
        };
        if build(unused).is_err() {
            return Err(e).context(
                "the C original must build from its one file and headers. If it calls functions of other files, record it with --original-cmd",
            );
        }
    }
    std::fs::write(dir.join("stamp"), stamp)?;
    Ok(bin)
}

// ---------------------------------------------------------------------------------------------
// Go

/// A Go function's parameters (name, type) and result types. For a method, the receiver is
/// the first parameter.
#[derive(Clone, Debug)]
pub struct GoProto {
    pub params: Vec<(String, String)>,
    pub results: Vec<String>,
    pub receiver: bool,
    /// The file's struct types: name, then each field's Go name and type.
    pub structs: Vec<GoStruct>,
    /// The body, from `{` to `}`, without comments.
    pub body: String,
    /// Type parameters with their constraints, `T comparable`.
    pub vars: Vec<(String, String)>,
}

pub type GoStruct = (String, Vec<(String, String)>);

/// `type Name struct { .. }` declarations with plain named fields (no embedding).
pub fn go_structs(source: &str) -> Vec<GoStruct> {
    let code = without_comments(source);
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(off) = code[from..].find("type ") {
        let at = from + off;
        from = at + 5;
        if at > 0 && !code.as_bytes()[at - 1].is_ascii_whitespace() {
            continue;
        }
        let rest = code[from..].trim_start();
        let name: String = rest
            .chars()
            .take_while(|c| *c == '_' || c.is_alphanumeric())
            .collect();
        let after = rest[name.len()..].trim_start();
        let Some(body) = after.strip_prefix("struct") else {
            continue;
        };
        let body = body.trim_start();
        if !body.starts_with('{') {
            continue;
        }
        let open = code.len() - body.len();
        let Some(close) = matching_paren(&code, open) else {
            continue;
        };
        let mut fields = Vec::new();
        let mut ok = true;
        for line in code[open + 1..close].split([';', '\n']) {
            // Drop a tag: `json:"x"`.
            let line = line.split('`').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let Some((names, ty)) = line.rsplit_once(char::is_whitespace) else {
                ok = false;
                break;
            };
            for n in names.split(',') {
                let n = n.trim();
                if n.is_empty() {
                    continue;
                }
                fields.push((n.to_string(), ty.trim().to_string()));
            }
        }
        if ok && !fields.is_empty() && !name.is_empty() {
            out.push((name, fields));
        }
        from = close;
    }
    out
}

/// The names and types in a Go parameter or result list. In `a, b int, s string` a name without a
/// type takes the next one; a list without names, `int, error`, gets `a0`, `a1`.
fn go_params(items: &[String]) -> Result<Vec<(String, String)>> {
    let items: Vec<&str> = items
        .iter()
        .map(|i| i.trim())
        .filter(|i| !i.is_empty())
        .collect();
    if items.iter().all(|i| !i.contains(char::is_whitespace)) {
        return Ok(items
            .iter()
            .enumerate()
            .map(|(i, t)| (format!("a{i}"), t.to_string()))
            .collect());
    }
    let mut out = Vec::new();
    let mut pending: Vec<&str> = Vec::new();
    for item in items {
        match item.split_once(char::is_whitespace) {
            Some((n, t)) => {
                pending.push(n);
                out.extend(
                    pending
                        .drain(..)
                        .map(|p| (p.to_string(), t.trim().to_string())),
                );
            }
            None => pending.push(item),
        }
    }
    if !pending.is_empty() {
        bail!("`{}` has no type", pending.join(", "));
    }
    Ok(out)
}

/// Finds `func NAME(`, or the method `func (r T) NAME(` for `T.NAME`, in Go source.
pub fn go_proto(source: &str, name: &str) -> Result<GoProto> {
    let code = without_comments(source);
    let structs = go_structs(source);
    let mut vars = Vec::new();
    let (receiver, start, needle_len) = match name.split_once('.') {
        Some((ty, method)) => {
            let mut found = None;
            let mut from = 0;
            while let Some(off) = code[from..].find("func (") {
                let at = from + off;
                from = at + 6;
                let Some(close) = matching_paren(&code, at + 5) else {
                    continue;
                };
                let recv = code[at + 6..close].trim();
                let rest = code[close + 1..].trim_start();
                let rty = recv.rsplit(char::is_whitespace).next().unwrap_or("");
                if rty.trim_start_matches('*') == ty
                    && rest.starts_with(method)
                    && rest[method.len()..].starts_with('(')
                {
                    let rname = recv.split_whitespace().next().unwrap_or("r");
                    let rname = if recv.contains(char::is_whitespace) {
                        rname
                    } else {
                        "r"
                    };
                    let start = code.len() - rest.len();
                    found = Some((
                        (rname.to_string(), rty.to_string()),
                        start,
                        method.len() + 1,
                    ));
                    break;
                }
            }
            let (recv, start, len) = found.with_context(|| {
                format!("no method `func (.. {ty}) {method}(` in the Go source")
            })?;
            (Some(recv), start, len)
        }
        None => {
            let needle = format!("func {name}(");
            match code.find(&needle) {
                Some(start) => (None, start, needle.len()),
                None => {
                    // `func NAME[T comparable](..)`
                    let start = code
                        .find(&format!("func {name}["))
                        .with_context(|| format!("no `func {name}(` in the Go source"))?;
                    let open = start + needle.len() - 1;
                    let close = matching_paren(&code, open).context("unclosed `[` in the func")?;
                    vars = go_params(&split_top(&code[open + 1..close])).with_context(|| {
                        format!("couldn't read the type parameters of `{name}`")
                    })?;
                    (None, start, close + 2 - start)
                }
            }
        }
    };
    let open = start + needle_len - 1;
    let close = matching_paren(&code, open).context("unclosed `(` in the func")?;
    let rest = &code[close + 1..];
    let brace = rest
        .find('{')
        .context("no body after the func's signature")?;
    let results_text = rest[..brace].trim();
    let mut params = go_params(&split_top(&code[open + 1..close]))
        .with_context(|| format!("couldn't read the parameters of `{name}`"))?;
    let is_method = receiver.is_some();
    if let Some(r) = receiver {
        params.insert(0, r);
    }
    let results = if results_text.is_empty() {
        vec![]
    } else if results_text.starts_with('(') {
        let inner = &results_text[1..results_text.len() - 1];
        go_params(&split_top(inner))
            .with_context(|| format!("couldn't read the results of `{name}`"))?
            .into_iter()
            .map(|(_, t)| t)
            .collect()
    } else {
        vec![results_text.to_string()]
    };
    let body_at = close + 1 + brace;
    let body = match matching_paren(&code, body_at) {
        Some(end) => code[body_at..=end].to_string(),
        None => String::new(),
    };
    Ok(GoProto {
        params,
        results,
        receiver: is_method,
        structs,
        body,
        vars,
    })
}

/// Whether a Go body changes the elements of its slice parameter `name` in place, which the
/// caller sees: `name[i] = ..`, `name[i] += ..`, a swap, `copy(name, ..)` or a sort. An
/// `append` doesn't count: the caller's slice keeps its length.
fn go_changes_slice(body: &str, name: &str) -> bool {
    let mut from = 0;
    while let Some(at) = crate::source::find_word(body, name, from) {
        from = at + name.len();
        let before = body[..at].trim_end();
        let after = &body[from..];
        // `name[..] =` or `name[..] op=`, but not `==`; also the left side of a swap,
        // `name[i], name[j] = ..`.
        if after.starts_with('[') {
            if let Some(close) = matching_paren(body, from) {
                let rest = body[close + 1..].trim_start();
                let assigned = rest.starts_with('=') && !rest.starts_with("==");
                let compound = [
                    "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>=", "++", "--",
                ]
                .iter()
                .any(|op| rest.starts_with(op));
                // Before it on its line, only other targets; after it, the ` = `.
                let line_start = body[..at].rfind('\n').map_or(0, |i| i + 1);
                let left = &body[line_start..at];
                let line_end = rest.find('\n').unwrap_or(rest.len());
                let swap = rest.starts_with(',')
                    && !left.contains(['=', '(', ':'])
                    && rest[..line_end].contains(" = ");
                if assigned || compound || swap {
                    return true;
                }
            }
        }
        // The first argument of a call that changes it.
        if after.trim_start().starts_with([')', ',']) {
            for call in [
                "copy(",
                "sort.Ints(",
                "sort.Strings(",
                "sort.Float64s(",
                "sort.Slice(",
                "sort.SliceStable(",
                "sort.Sort(",
                "sort.Stable(",
                "slices.Sort(",
                "slices.SortFunc(",
                "slices.SortStableFunc(",
                "slices.Reverse(",
            ] {
                if before.ends_with(call) {
                    return true;
                }
            }
        }
    }
    false
}

fn go_to_rust(t: &str, arg: bool, structs: &[GoStruct]) -> Result<String> {
    if structs.iter().any(|(n, _)| n == t) {
        return Ok(if arg { format!("&{t}") } else { t.to_string() });
    }
    if let Some(inner) = t.strip_prefix('*') {
        if arg && structs.iter().any(|(n, _)| n == inner) {
            return Ok(format!("&mut {inner}"));
        }
        bail!("the Go pointer type `{t}` is bridged only as a parameter to a struct of the file");
    }
    if let Some(elem) = t.strip_prefix("[]") {
        let e = go_to_rust(elem, false, structs)?;
        return Ok(if arg {
            format!("&[{e}]")
        } else {
            format!("Vec<{e}>")
        });
    }
    if let Some(rest) = t.strip_prefix('[') {
        if let Some((n, elem)) = rest.split_once(']') {
            if n.chars().all(|c| c.is_ascii_digit()) && !n.is_empty() {
                return Ok(format!("[{}; {n}]", go_to_rust(elem, false, structs)?));
            }
        }
    }
    Ok(match t {
        "int" | "int64" => "i64".into(),
        "int32" => "i32".into(),
        "int16" => "i16".into(),
        "int8" => "i8".into(),
        "uint" | "uint64" => "u64".into(),
        "uint32" => "u32".into(),
        "uint16" => "u16".into(),
        "uint8" | "byte" => "u8".into(),
        "uintptr" => "usize".into(),
        "bool" => "bool".into(),
        "float64" => "f64".into(),
        "rune" => "char".into(),
        "string" => {
            if arg {
                "&str".into()
            } else {
                "String".into()
            }
        }
        "float32" => bail!("`float32` has no Rattle type here (only f64): wrap the function"),
        other => bail!(
            "the Go type `{other}` has no built-in mapping: wrap the function in one with plain types, or pass --sig"
        ),
    })
}

/// The Rattle signature of a Go function, named in snake case. `(T, error)` becomes
/// `Result<T, String>`, an `error` alone `Result<(), String>`, and other result lists a tuple.
/// `extra`: what was declared with `--types`, such as the type that stands for a parameter.
pub fn infer_go(source: &str, name: &str, extra: &[crate::sig::StructDecl]) -> Result<Signature> {
    let proto = go_proto(source, name)?;
    // A type parameter is passed on like a struct, by reference.
    let mut named = proto.structs.clone();
    named.extend(proto.vars.iter().map(|(v, _)| (v.clone(), vec![])));
    let structs = &named;
    for t in proto.params.iter().map(|(_, t)| t).chain(&proto.results) {
        let of = t.trim_start_matches(['[', ']', '*']);
        if crate::sig::is_ident(of) && source.contains(&format!("type {of} interface")) {
            bail!(
                "`{of}` is a Go interface, which can't be bridged from Go yet: wrap the function in one that takes plain values, or bridge what each type's method does"
            );
        }
    }
    let mut params = Vec::new();
    for (i, (n, t)) in proto.params.iter().enumerate() {
        let pname = match (i, proto.receiver, name.split_once('.')) {
            (0, true, Some((ty, _))) => crate::sig::receiver_name(ty),
            _ => snake_case(n),
        };
        let mut rust = go_to_rust(t, true, structs)?;
        // A slice that the body changes in place: the caller sees the new elements.
        if t.starts_with("[]") && go_changes_slice(&proto.body, n) {
            rust = rust.replacen("&[", "&mut [", 1);
        }
        params.push(format!("{pname}: {rust}"));
    }
    let r = &proto.results;
    let ret = match r.len() {
        0 => String::new(),
        1 if r[0] == "error" => " -> Result<(), String>".into(),
        1 => format!(" -> {}", go_to_rust(&r[0], false, structs)?),
        2 if r[1] == "error" => {
            format!(" -> Result<{}, String>", go_to_rust(&r[0], false, structs)?)
        }
        _ => {
            let ts: Result<Vec<String>> = r.iter().map(|t| go_to_rust(t, false, structs)).collect();
            format!(" -> ({})", ts?.join(", "))
        }
    };
    // The structs as Rust declarations, fields in snake case and in the same order.
    let mut env = Vec::new();
    for (sname, fields) in &proto.structs {
        let mut fs = Vec::new();
        for (f, t) in fields {
            match go_to_rust(t, false, structs) {
                Ok(rt) => fs.push((snake_case(f), rt)),
                Err(_) => break,
            }
        }
        if fs.len() == fields.len() {
            env.push(crate::sig::StructDecl::new(sname, fs));
        }
    }
    let fname = match name.split_once('.') {
        Some((ty, method)) => crate::sig::method_unit(ty, &snake_case(method)),
        None => snake_case(name),
    };
    let vars: Vec<String> = proto
        .vars
        .iter()
        .map(|(v, constraint)| go_bound(v, constraint))
        .collect::<Result<_>>()?;
    let angle = if vars.is_empty() {
        String::new()
    } else {
        format!("<{}>", vars.join(", "))
    };
    env.extend(extra.iter().cloned());
    Signature::parse_with(
        &format!("fn {fname}{angle}({}){ret}", params.join(", ")),
        &env,
    )
}

/// A Go type parameter as Rust writes it. Go's `cmp.Ordered` has floats, whose order isn't total:
/// the port is for the types with a total one.
fn go_bound(var: &str, constraint: &str) -> Result<String> {
    Ok(match constraint.rsplit('.').next().unwrap_or(constraint) {
        "any" | "interface{}" => var.to_string(),
        "comparable" => format!("{var}: PartialEq"),
        "Ordered" => format!("{var}: Ord"),
        _ => bail!(
            "the Go constraint `{constraint}` has no Rust bound here: give the signature with --sig \"fn name<{var}: ..>(..)\""
        ),
    })
}

/// The Go type that a Rust type stands in for, as an argument of a generic function.
fn go_type(ty: &Ty) -> Result<String> {
    use crate::sig::IntKind as I;
    Ok(match ty {
        Ty::Int(k) => match k {
            I::U8 => "uint8",
            I::U16 => "uint16",
            I::U32 => "uint32",
            I::U64 | I::Usize => "uint64",
            I::I8 => "int8",
            I::I16 => "int16",
            I::I32 => "int32",
            I::I64 | I::Isize => "int64",
        }
        .into(),
        Ty::Bool => "bool".into(),
        Ty::F64 => "float64".into(),
        Ty::Char => "rune".into(),
        Ty::Str { .. } => "string".into(),
        Ty::List { elem, .. } => format!("[]{}", go_type(elem)?),
        Ty::Array { elem, len } => format!("[{len}]{}", go_type(elem)?),
        Ty::Struct { name, .. } => name.clone(),
        t => bail!("`{t}` can't stand for a type parameter of a Go original"),
    })
}

/// A Go type with the types that stand for the function's type parameters in their place.
fn go_instance(t: &str, vars: &[(String, String)]) -> String {
    let mut out = String::new();
    let mut word = String::new();
    for c in t.chars().chain([' ']) {
        if c == '_' || c.is_alphanumeric() {
            word.push(c);
            continue;
        }
        match vars.iter().find(|(v, _)| *v == word) {
            Some((_, stands)) => out.push_str(stands),
            None => out.push_str(&word),
        }
        word.clear();
        out.push(c);
    }
    out.trim_end().to_string()
}

const GO_WATCH: &str = include_str!("watch/runtime.go");
const GO_REWRITE: &str = include_str!("watch/rewrite.go");

/// Rewrites copies of a Go package's files so that they note each number that wraps around: each file's own
/// path, and its copy.
pub fn rewrite_go(original: &Path, files: &[(PathBuf, PathBuf)], dir: &Path) -> Result<()> {
    let tool = dir.join("rewrite.go");
    std::fs::write(&tool, GO_REWRITE)?;
    let package = std::fs::canonicalize(original)?;
    let mut cmd = Command::new("go");
    cmd.arg("run")
        .arg(std::fs::canonicalize(&tool)?)
        .arg(package.parent().context("the original has no folder")?)
        .env("GOTOOLCHAIN", "local")
        .current_dir(dir);
    for (name, copy) in files {
        cmd.arg(std::fs::canonicalize(name)?)
            .arg(std::fs::canonicalize(copy)?);
    }
    run_compiler(&mut cmd, "the rewriter for Go")
}

const GO_RUNTIME: &str = r#"
type raIn struct {
	s   string
	i   int
	bad bool
}

func (p *raIn) peek() byte {
	if p.i < len(p.s) {
		return p.s[p.i]
	}
	return 0
}

func (p *raIn) expect(c byte) {
	if p.peek() == c {
		p.i++
	} else {
		p.bad = true
	}
}

func (p *raIn) digits() string {
	st := p.i
	if p.peek() == '-' {
		p.i++
	}
	for p.peek() >= '0' && p.peek() <= '9' {
		p.i++
	}
	return p.s[st:p.i]
}

func raI(p *raIn) int64 {
	v, err := strconv.ParseInt(p.digits(), 10, 64)
	if err != nil {
		p.bad = true
	}
	return v
}

func raU(p *raIn) uint64 {
	v, err := strconv.ParseUint(p.digits(), 10, 64)
	if err != nil {
		p.bad = true
	}
	return v
}

func raB(p *raIn) bool {
	c := p.peek()
	p.i++
	if c != 't' && c != 'f' {
		p.bad = true
	}
	return c == 't'
}

func raF(p *raIn) float64 {
	p.expect('d')
	if p.i+16 > len(p.s) {
		p.bad = true
		return 0
	}
	b, err := strconv.ParseUint(p.s[p.i:p.i+16], 16, 64)
	if err != nil {
		p.bad = true
	}
	p.i += 16
	return math.Float64frombits(b)
}

func raS(p *raIn) string {
	p.expect('x')
	st := p.i
	for {
		c := p.peek()
		if (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f') {
			p.i++
		} else {
			break
		}
	}
	b, err := hex.DecodeString(p.s[st:p.i])
	if err != nil {
		p.bad = true
	}
	return string(b)
}

func raC(p *raIn) rune {
	p.expect('c')
	return rune(raU(p))
}

func raHex(s string) string { return hex.EncodeToString([]byte(s)) }

func raPutS(b *strings.Builder, s string) {
	b.WriteByte('x')
	b.WriteString(raHex(s))
}

func raPutF(b *strings.Builder, f float64) {
	b.WriteString(fmt.Sprintf("d%016x", math.Float64bits(f)))
}
"#;

fn is_byte(ty: &Ty) -> bool {
    *ty == Ty::Int(crate::sig::IntKind::U8)
}

/// Go code that reads a value of Go type `t` (Rattle type `ty`) from `p`.
fn go_read(t: &str, ty: &Ty, structs: &[GoStruct]) -> Result<String> {
    let t = t.trim_start_matches('*');
    Ok(match ty {
        Ty::Int(k) if k.signed() => format!("{t}(raI(p))"),
        Ty::Int(_) => format!("{t}(raU(p))"),
        Ty::Bool => "raB(p)".into(),
        Ty::F64 => "raF(p)".into(),
        Ty::Str { .. } => "raS(p)".into(),
        Ty::Char => "raC(p)".into(),
        // A Go string holds any bytes, UTF-8 or not, so its port may take `&[u8]`.
        Ty::List { elem, .. } if t == "string" && is_byte(elem) => {
            format!("string({})", go_read("[]byte", ty, structs)?)
        }
        Ty::List { elem, .. } => {
            let et = t.strip_prefix("[]").with_context(|| {
                format!("the Go type `{t}` isn't a slice: a `{ty}` stands for one, or `&[u8]` for a string")
            })?;
            let read = go_read(et, elem, structs)?;
            format!(
                "func() {t} {{ out := {t}{{}}; p.expect('['); if p.peek() != ']' {{ for {{ out = append(out, {read}); if p.bad {{ break }}; if p.peek() == ',' {{ p.i++; continue }}; break }} }}; p.expect(']'); return out }}()"
            )
        }
        Ty::Array { elem, len } => {
            let et = t.split_once(']').map(|x| x.1).context("a Go array")?;
            let read = go_read(et, elem, structs)?;
            format!(
                "func() {t} {{ var out {t}; p.expect('['); for k := 0; k < {len}; k++ {{ if k > 0 {{ p.expect(',') }}; out[k] = {read} }}; p.expect(']'); return out }}()"
            )
        }
        Ty::Struct { fields, .. } => {
            let (_, gfields) = structs
                .iter()
                .find(|(n, _)| n == t)
                .with_context(|| format!("no Go struct `{t}`"))?;
            let mut body = format!("func() {t} {{ var out {t}; p.expect('{{'); ");
            for (k, ((_, fty), (gname, gty))) in fields.iter().zip(gfields).enumerate() {
                if k > 0 {
                    body.push_str("p.expect(','); ");
                }
                let _ = write!(body, "out.{gname} = {}; ", go_read(gty, fty, structs)?);
            }
            body.push_str("p.expect('}'); return out }()");
            body
        }
        Ty::Ref(inner) => go_read(t, inner, structs)?,
        other => bail!("the Go harness can't pass a `{other}`"),
    })
}

/// Go statements that print `expr`, of Go type `t` (Rattle type `ty`), to `b`.
fn go_put(t: &str, ty: &Ty, expr: &str, structs: &[GoStruct]) -> Result<String> {
    let t = t.trim_start_matches('*');
    Ok(match ty {
        Ty::Int(k) if k.signed() => format!("b.WriteString(strconv.FormatInt(int64({expr}), 10))"),
        Ty::Int(_) => format!("b.WriteString(strconv.FormatUint(uint64({expr}), 10))"),
        Ty::Bool => format!("if {expr} {{ b.WriteByte('t') }} else {{ b.WriteByte('f') }}"),
        Ty::F64 => format!("raPutF(&b, {expr})"),
        Ty::Str { .. } => format!("raPutS(&b, {expr})"),
        Ty::Char => format!("b.WriteString(\"c\" + strconv.FormatInt(int64({expr}), 10))"),
        Ty::Unit => "b.WriteByte('u')".into(),
        Ty::List { elem, .. } if t == "string" && is_byte(elem) => {
            go_put("[]byte", ty, &format!("[]byte({expr})"), structs)?
        }
        Ty::List { elem, .. } | Ty::Array { elem, .. } => {
            let et = if let Some(e) = t.strip_prefix("[]") {
                e
            } else {
                t.split_once(']').map(|x| x.1).context("a Go array")?
            };
            let put = go_put(et, elem, "x", structs)?;
            format!(
                "b.WriteByte('['); for k, x := range {expr} {{ if k > 0 {{ b.WriteByte(',') }}; {put} }}; b.WriteByte(']')"
            )
        }
        Ty::Struct { fields, .. } => {
            let (_, gfields) = structs
                .iter()
                .find(|(n, _)| n == t)
                .with_context(|| format!("no Go struct `{t}`"))?;
            let mut body = String::from("b.WriteByte('{'); ");
            for (k, ((_, fty), (gname, gty))) in fields.iter().zip(gfields).enumerate() {
                if k > 0 {
                    body.push_str("b.WriteByte(','); ");
                }
                let _ = write!(
                    body,
                    "{{ {} }}; ",
                    go_put(gty, fty, &format!("{expr}.{gname}"), structs)?
                );
            }
            body.push_str("b.WriteByte('}')");
            body
        }
        Ty::Ref(inner) => go_put(t, inner, expr, structs)?,
        other => bail!("the Go harness can't print a `{other}`"),
    })
}

/// The Go harness (package main) for `sig`, calling `function` with types from `proto`.
pub fn go_harness(sig: &Signature, function: &str, proto: &GoProto, watch: bool) -> Result<String> {
    if proto.params.len() != sig.params.len() {
        bail!(
            "`{function}` takes {} parameters in Go, but the signature has {}",
            proto.params.len(),
            sig.params.len()
        );
    }
    let mut s = String::from(
        "// Generated by rattle-anything: replays cases against a Go original.\n\n\
         package main\n\nimport (\n\t\"bufio\"\n\t\"encoding/hex\"\n\t\"fmt\"\n\t\"math\"\n\t\"os\"\n\t\"strconv\"\n\t\"strings\"\n)\n",
    );
    s.push_str(GO_RUNTIME);
    if watch {
        s = s.replacen("\t\"os\"\n", "\t\"os\"\n\t\"runtime\"\n", 1);
        s = s.replacen(
            "\t\"strings\"\n",
            "\t\"strings\"\n\t\"sync\"\n\t\"sync/atomic\"\n",
            1,
        );
        s.push_str(GO_WATCH);
    }
    s.push_str("\nfunc raCase(p *raIn) (answer string) {\n\tdefer func() {\n\t\tif r := recover(); r != nil {\n");
    if watch {
        s.push_str("\t\t\traPlace()\n");
    }
    s.push_str("\t\t\tanswer = \"err\\t\" + raHex(fmt.Sprint(r))\n\t\t}\n\t}()\n");
    let structs = &proto.structs;
    if proto.vars.len() != sig.vars().len() {
        bail!(
            "`{function}` has {} type parameters in Go, but the signature has {}",
            proto.vars.len(),
            sig.vars().len()
        );
    }
    let stands: Vec<(String, String)> = proto
        .vars
        .iter()
        .zip(sig.vars())
        .map(|((name, _), v)| Ok((name.clone(), go_type(&v.stands)?)))
        .collect::<Result<_>>()?;
    let mut args = Vec::new();
    for (i, (param, (_, gt))) in sig.params.iter().zip(&proto.params).enumerate() {
        let gt = &go_instance(gt, &stands);
        let read = go_read(gt, &param.ty, structs)?;
        let _ = writeln!(s, "\tp.expect('\\t')\n\ta{i} := {read}");
        // A pointer parameter gets the address of a value read in full; a method's pointer
        // receiver takes it on its own.
        let by_pointer = gt.starts_with('*') && !(i == 0 && proto.receiver);
        args.push(if by_pointer {
            format!("&a{i}")
        } else {
            format!("a{i}")
        });
    }
    s.push_str("\tif p.bad || p.i != len(p.s) {\n\t\treturn \"err\\t\" + raHex(\"rattle-anything: unreadable case\")\n\t}\n");
    // A slice that the function changes is a `&mut` in the signature, so another one shouldn't change.
    let held: Vec<usize> = (0..sig.params.len())
        .filter(|i| watch && !sig.params[*i].mutable && proto.params[*i].1.contains("[]"))
        .collect();
    for i in &held {
        let _ = writeln!(s, "\th{i} := fmt.Sprintf(\"%v\", a{i})");
    }
    s.push_str("\tvar b strings.Builder\n");
    let r: &Vec<String> = &proto
        .results
        .iter()
        .map(|t| go_instance(t, &stands))
        .collect();
    let function = &if stands.is_empty() {
        function.to_string()
    } else {
        let types: Vec<&str> = stands.iter().map(|(_, t)| t.as_str()).collect();
        format!("{function}[{}]", types.join(", "))
    };
    let call = match (proto.receiver, function.split_once('.')) {
        (true, Some((_, method))) => format!("a0.{method}({})", args[1..].join(", ")),
        _ => format!("{function}({})", args.join(", ")),
    };
    let muts: Vec<usize> = sig
        .params
        .iter()
        .enumerate()
        .filter(|(_, p)| p.mutable)
        .map(|(i, _)| i)
        .collect();
    if !muts.is_empty() {
        s.push_str("\tb.WriteByte('(')\n");
    }
    match (&sig.ret, r.len()) {
        (Ty::Unit, 0) => {
            let _ = writeln!(s, "\t{call}\n\tb.WriteByte('u')");
        }
        (Ty::Result(ok, _), _) if r.last().is_some_and(|t| t == "error") => {
            if r.len() == 1 {
                let _ = writeln!(
                    s,
                    "\terr := {call}\n\tif err != nil {{\n\t\tb.WriteString(\"e\")\n\t\traPutS(&b, err.Error())\n\t}} else {{\n\t\tb.WriteString(\"ku\")\n\t}}"
                );
            } else {
                let put = go_put(&r[0], ok, "v", structs)?;
                let _ = writeln!(
                    s,
                    "\tv, err := {call}\n\tif err != nil {{\n\t\tb.WriteString(\"e\")\n\t\traPutS(&b, err.Error())\n\t}} else {{\n\t\tb.WriteString(\"k\")\n\t\t{put}\n\t}}"
                );
            }
        }
        (Ty::Tuple(ts), n) if n == ts.len() && n > 1 => {
            let names: Vec<String> = (0..n).map(|k| format!("r{k}")).collect();
            let _ = writeln!(s, "\t{} := {call}\n\tb.WriteByte('(')", names.join(", "));
            for (k, t) in ts.iter().enumerate() {
                if k > 0 {
                    s.push_str("\tb.WriteByte(',')\n");
                }
                let _ = writeln!(s, "\t{}", go_put(&r[k], t, &names[k], structs)?);
            }
            s.push_str("\tb.WriteByte(')')\n");
        }
        (ret, 1) => {
            let _ = writeln!(s, "\tr := {call}\n\t{}", go_put(&r[0], ret, "r", structs)?);
        }
        (ret, n) => bail!("`{function}` returns {n} values in Go, which don't fit `{ret}`"),
    }
    for i in &held {
        let _ = writeln!(
            s,
            "\tif h{i} != fmt.Sprintf(\"%v\", a{i}) {{\n\t\traNotes = append(raNotes, \"changed||{i}\")\n\t}}"
        );
    }
    for i in &muts {
        let _ = writeln!(
            s,
            "\tb.WriteByte(',')\n\t{}",
            go_put(
                &proto.params[*i].1,
                &sig.params[*i].ty,
                &format!("a{i}"),
                structs
            )?
        );
    }
    if !muts.is_empty() {
        s.push_str("\tb.WriteByte(')')\n");
    }
    s.push_str("\treturn \"ok\\t\" + b.String()\n}\n\n");
    s.push_str(
        "func main() {\n\tout := bufio.NewWriter(os.Stdout)\n\tfmt.Fprintln(out, \"ready\")\n\tout.Flush()\n\
         \tin := bufio.NewReaderSize(os.Stdin, 1<<20)\n\tfor {\n\t\tline, err := in.ReadString('\\n')\n\
         \t\tline = strings.TrimRight(line, \"\\n\")\n\t\tif line != \"\" && line[0] != '#' {\n\
         \t\t\tp := &raIn{s: line}\n\t\t\tid := p.digits()\n",
    );
    s.push_str(if watch {
        "\t\t\traNotes, raSeen = nil, map[string]bool{}\n\t\t\traStart()\n\t\t\tanswer := raCase(p)\n\t\t\traWent()\n\t\t\tfor _, n := range raNotes {\n\
         \t\t\t\tfmt.Fprintf(out, \"%s\\tnote\\t%s\\n\", id, raHex(n))\n\t\t\t}\n\t\t\tfmt.Fprintf(out, \"%s\\t%s\\n\", id, answer)\n"
    } else {
        "\t\t\tfmt.Fprintf(out, \"%s\\t%s\\n\", id, raCase(p))\n"
    });
    s.push_str("\t\t\tout.Flush()\n\t\t}\n\t\tif err != nil {\n\t\t\tbreak\n\t\t}\n\t}\n}\n");
    Ok(s)
}

/// Builds the harness for a Go original: in its own package when a `go.mod` covers it, else, or
/// if that fails, in a throwaway module with a copy of the package's files as package main.
/// With `watch`, it notes each number that wraps around.
pub fn build_go(
    sig: &Signature,
    function: &str,
    path: &Path,
    dir: &Path,
    watch: bool,
) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let source = std::fs::read_to_string(path)?;
    let siblings = crate::package::go_siblings(path, &source);
    let proto = go_proto(&go_package_source(path, &source), function)?;
    let main = go_harness(sig, function, &proto, watch)?;
    let in_module = match crate::package::build_go_in_module(path, &main, dir, watch) {
        Ok(Some(bin)) => return Ok(bin),
        Ok(None) => None,
        Err(e) => Some(e),
    };
    let mut files = vec![(
        "original.go".to_string(),
        crate::package::go_file(&source, true),
    )];
    for (p, text) in &siblings {
        // The name may end in a platform, `_linux.go`, which Go goes by.
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        files.push((
            format!("original_{name}"),
            crate::package::go_file(text, true),
        ));
    }
    let all: String = files.iter().map(|(n, t)| format!("{n}\n{t}")).collect();
    let stamp = crate::gate::hash(&format!("{main}\n{all}"));
    let bin = dir.join("harness");
    if bin.exists() && std::fs::read_to_string(dir.join("stamp")).is_ok_and(|s| s == stamp) {
        return Ok(bin);
    }
    let copy = dir.join("copy");
    if copy.exists() {
        std::fs::remove_dir_all(&copy)?;
    }
    std::fs::create_dir_all(&copy)?;
    std::fs::write(
        copy.join("go.mod"),
        "module rattleanything/harness\n\ngo 1.21\n",
    )?;
    for (name, text) in &files {
        std::fs::write(copy.join(name), text)?;
    }
    std::fs::write(copy.join("harness_main.go"), &main)?;
    if watch {
        let names = std::iter::once(path).chain(siblings.iter().map(|(p, _)| p.as_path()));
        let named: Vec<(PathBuf, PathBuf)> = names
            .zip(&files)
            .map(|(p, (f, _))| (p.to_path_buf(), copy.join(f)))
            .collect();
        rewrite_go(path, &named, dir)?;
    }
    let built = run_compiler(
        Command::new("go")
            .args(["build", "-o", "../harness", "."])
            .current_dir(&copy)
            .env("GOFLAGS", "-mod=mod")
            .env("GOTOOLCHAIN", "local"),
        "go build",
    );
    if let Err(e) = built {
        return Err(in_module.unwrap_or(e));
    }
    std::fs::write(dir.join("stamp"), stamp)?;
    Ok(bin)
}

/// A Go file followed by the rest of its package, which may declare the structs it uses.
pub fn go_package_source(path: &Path, source: &str) -> String {
    let mut all = source.to_string();
    for (_, text) in crate::package::go_siblings(path, source) {
        all.push('\n');
        all.push_str(&text);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_turn_to_snake_case() {
        assert_eq!(snake_case("Clamp"), "clamp");
        assert_eq!(snake_case("ParseURL"), "parse_url");
        assert_eq!(snake_case("clampValue"), "clamp_value");
        assert_eq!(snake_case("HTTPServer"), "http_server");
        assert_eq!(snake_case("Type"), "type_");
    }

    #[test]
    fn a_go_string_can_be_bytes() {
        let src = "package p\nfunc Trim(s string) string { return s }\n";
        let sig = Signature::parse("fn trim(s: &[u8]) -> Vec<u8>").unwrap();
        let main = go_harness(&sig, "Trim", &go_proto(src, "Trim").unwrap(), false).unwrap();
        assert!(main.contains("a0 := string(func() []byte"), "{main}");
        assert!(main.contains("range []byte(r)"), "{main}");
        let words = Signature::parse("fn trim(s: &[u16]) -> Vec<u8>").unwrap();
        let e = go_harness(&words, "Trim", &go_proto(src, "Trim").unwrap(), false).unwrap_err();
        assert!(format!("{e:#}").contains("isn't a slice"), "{e:#}");
    }

    #[test]
    fn reads_go_type_parameters() {
        let src = "package p\nfunc Index[T comparable](xs []T, y T) int { return 0 }\n\
                   func Merge[K cmp.Ordered, V any](a map[K]V) {}\nfunc Max[T cmp.Ordered](xs []T) (T, error) { }\n";
        assert_eq!(
            infer_go(src, "Index", &[]).unwrap().to_string(),
            "fn index<T: PartialEq>(xs: &[T], y: &T) -> i64"
        );
        let words = [crate::sig::StructDecl::alias("T", "String")];
        let max = infer_go(src, "Max", &words).unwrap();
        assert_eq!(
            max.to_string(),
            "fn max<T: Ord>(xs: &[T]) -> Result<T, String>"
        );
        let proto = go_proto(src, "Max").unwrap();
        let main = go_harness(&max, "Max", &proto, false).unwrap();
        assert!(main.contains("Max[string](a0)"), "{main}");
    }

    #[test]
    fn reads_c_prototypes() {
        let src = "#include <stdint.h>\n/* sum */\nstatic int64_t sum(const int32_t *xs, size_t n) {\n  return 0;\n}\n\
                   void fill(uint8_t *buf, int len, uint8_t v) { }\nint count(const char *s) { return 0; }\n";
        assert_eq!(
            infer_c(src, "sum").unwrap().to_string(),
            "fn sum(xs: &[i32]) -> i64"
        );
        assert_eq!(
            infer_c(src, "fill").unwrap().to_string(),
            "fn fill(buf: &mut [u8], v: u8)"
        );
        assert_eq!(
            infer_c(src, "count").unwrap().to_string(),
            "fn count(s: &str) -> i32"
        );
        assert!(infer_c("int f(int *p) { return 0; }", "f").is_err());
    }

    #[test]
    fn a_c_function_can_return_a_buffer() {
        let infer = |src: &str| infer_c(src, "f").map(|s| s.to_string());
        assert_eq!(
            infer("uint8_t *f(const int *xs, size_t n, bool b, size_t *len) { return 0; }")
                .unwrap(),
            "fn f(xs: &[i32], b: bool) -> Option<Vec<u8>>"
        );
        // Without a length, there is no telling where it ends.
        for src in [
            "uint8_t *f(const int *xs, size_t n) { return 0; }",
            "uint8_t *f(const int *xs, size_t n, const size_t *len) { return 0; }",
        ] {
            assert!(infer(src).is_err(), "{src}");
        }
    }

    #[test]
    fn reads_go_prototypes() {
        let src = "package geo\n\n// Clamp limits x.\nfunc Clamp(x, lo, hi int) int { return x }\n\
                   func Parse(s string) (int64, error) { return 0, nil }\nfunc Split(xs []int32, k int) ([]int32, bool) { return xs, true }\n";
        assert_eq!(
            infer_go(src, "Clamp", &[]).unwrap().to_string(),
            "fn clamp(x: i64, lo: i64, hi: i64) -> i64"
        );
        assert_eq!(
            infer_go(src, "Parse", &[]).unwrap().to_string(),
            "fn parse(s: &str) -> Result<i64, String>"
        );
        assert_eq!(
            infer_go(src, "Split", &[]).unwrap().to_string(),
            "fn split(xs: &[i32], k: i64) -> (Vec<i32>, bool)"
        );
    }

    #[test]
    fn reads_go_structs_and_methods() {
        let src = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/originals/tally.go"),
        )
        .unwrap();
        let structs = go_structs(&src);
        assert_eq!(structs.len(), 2);
        assert_eq!(structs[0].0, "Point");
        // `X, Y int` is two fields; the tag is not a field.
        let names: Vec<&str> = structs[0].1.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["X", "Y", "Tag"]);
        assert_eq!(
            infer_go(&src, "Mid", &[]).unwrap().to_string(),
            "fn mid(a: &Point, b: &Point) -> Point"
        );
        // A pointer parameter can be changed: it is compared after the call.
        assert_eq!(
            infer_go(&src, "Shift", &[]).unwrap().to_string(),
            "fn shift(p: &mut Point, dx: i64) -> Result<(), String>"
        );
        // A method's receiver is the first parameter, `&mut` for a pointer receiver.
        assert_eq!(
            infer_go(&src, "Tally.Bump", &[]).unwrap().to_string(),
            "fn tally_bump(tally: &mut Tally, times: i64) -> i64"
        );
        assert_eq!(
            infer_go(&src, "Tally.Peek", &[]).unwrap().to_string(),
            "fn tally_peek(tally: &Tally) -> i64"
        );
        let sig = infer_go(&src, "Tally.Bump", &[]).unwrap();
        let proto = go_proto(&src, "Tally.Bump").unwrap();
        let h = go_harness(&sig, "Tally.Bump", &proto, false).unwrap();
        assert!(h.contains("a0.Bump("), "{h}");
    }

    #[test]
    fn reads_c_structs() {
        let src = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/originals/rect.c"),
        )
        .unwrap();
        let structs = c_structs(&src);
        assert_eq!(structs.len(), 2);
        assert_eq!(structs[0].rust, "Point");
        assert_eq!(structs[0].c, ["struct point"]);
        // `int32_t x, y;` is two fields.
        assert_eq!(structs[0].fields.len(), 2);
        // `box_t` loses its `_t`, then gains a `T` so as not to shadow Rust's `Box`.
        assert_eq!(structs[1].rust, "BoxT");
        assert_eq!(structs[1].c, ["box_t"]);
        assert_eq!(
            infer_c(&src, "mid").unwrap().to_string(),
            "fn mid(a: &Point, b: &Point) -> Point"
        );
        assert_eq!(
            infer_c(&src, "grow").unwrap().to_string(),
            "fn grow(b: &mut BoxT, k: i32) -> bool"
        );
        assert_eq!(
            infer_c(&src, "area").unwrap().to_string(),
            "fn area(b: &BoxT) -> i64"
        );
        // A struct with a pointer field isn't read.
        assert!(c_structs("struct s { char *name; int n; };").is_empty());
    }

    #[test]
    fn finds_go_slices_changed_in_place() {
        for body in [
            "{ xs[0] = 1 }",
            "{ xs[i] += 2 }",
            "{ xs[i]++ }",
            "{ xs[i], xs[j] = xs[j], xs[i] }",
            "{ sort.Ints(xs) }",
            "{ copy(xs, ys) }",
            "{ slices.Reverse(xs) }",
        ] {
            assert!(go_changes_slice(body, "xs"), "{body}");
        }
        for body in [
            "{ return xs[0] == 1 }",
            "{ y = f(xs[0], 1) }",
            "{ a, b := xs[0], xs[1] }",
            "{ xs = append(xs, 1) }",
            "{ copy(ys, xs) }",
            "{ xsum[0] = 1 }",
        ] {
            assert!(!go_changes_slice(body, "xs"), "{body}");
        }
        let src = "package p\nfunc Zero(xs []int32, k int) bool { xs[k] = 0; return true }\n";
        assert_eq!(
            infer_go(src, "Zero", &[]).unwrap().to_string(),
            "fn zero(xs: &mut [i32], k: i64) -> bool"
        );
    }
}
