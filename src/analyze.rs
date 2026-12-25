//! `analyze`: rank a repository's functions by how ready they are for Rattle, and say which rung
//! of the ladder to start each one on. No model, no network, no changes to the code.

use crate::check::Report;
use crate::lacks::{self, Lack};
use crate::scaffold::detect_lang;
use crate::sig;
use crate::source;
use anyhow::Result;
use serde::Serialize;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::path::{Path, PathBuf};

const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    "out",
    "venv",
    ".venv",
    "__pycache__",
    ".tox",
    ".mypy_cache",
    ".next",
    "vendor",
    ".rattle-anything",
    "third_party",
];

#[derive(Clone, Debug, Serialize)]
pub struct Candidate {
    pub function: String,
    pub file: String,
    pub line: usize,
    pub lang: String,
    pub lines: usize,
    pub score: i32,
    pub start_level: String,
    pub signature: Option<String>,
    pub notes: Vec<String>,
    /// What it uses that Rattle has nothing for.
    pub lacks: Vec<Lack>,
    pub leaf: bool,
}

#[derive(Default, Serialize)]
pub struct Blockers {
    pub file: String,
    pub items: Vec<String>,
}

struct Func {
    name: String,
    line: usize,
    body: String,
    method: bool,
}

pub fn analyze(root: &Path, limit: usize) -> Result<Report> {
    let mut files = Vec::new();
    // One file, or a folder's.
    let file = root;
    let root = if root.is_file() {
        files.push(root.to_path_buf());
        root.parent().unwrap_or(root)
    } else {
        walk(root, &mut files);
        root
    };
    let mut funcs: Vec<(PathBuf, String, Func, std::rc::Rc<str>)> = Vec::new();
    let mut blockers: Vec<Blockers> = Vec::new();
    let mut lacks: HashMap<(PathBuf, usize), Vec<Lack>> = HashMap::new();
    let mut other_langs: HashSet<&str> = HashSet::new();
    for f in &files {
        let Some(lang) = detect_lang(f) else { continue };
        let Ok(text) = std::fs::read_to_string(f) else {
            continue;
        };
        if text.len() > 2_000_000 {
            continue;
        }
        let found = match lang {
            "python" | "typescript" | "javascript" | "rust" | "go" | "c" => funcs_in(lang, &text),
            _ => {
                other_langs.insert(lang);
                vec![]
            }
        };
        for (line, l) in lacks_among(lang, f, &text, &found) {
            lacks.insert((f.clone(), line), l);
        }
        if lang == "rust" {
            let b = rust_blockers(&text);
            if !b.is_empty() {
                blockers.push(Blockers {
                    file: rel(f, root),
                    items: b,
                });
            }
        }
        let text: std::rc::Rc<str> = text.into();
        for func in found {
            funcs.push((f.clone(), lang.to_string(), func, text.clone()));
        }
    }
    if root.join("build.rs").exists() {
        blockers.push(Blockers {
            file: "build.rs".into(),
            items: vec!["build scripts: Rattle has none".into()],
        });
    }
    let names: HashSet<String> = funcs.iter().map(|(_, _, f, _)| f.name.clone()).collect();
    let mut cands: Vec<Candidate> = funcs
        .iter()
        .filter(|(_, _, f, _)| {
            !f.name.starts_with("test") && f.name != "main" && f.name != "__init__"
        })
        .map(|(path, lang, f, text)| {
            let lacks = lacks
                .get(&(path.clone(), f.line))
                .cloned()
                .unwrap_or_default();
            assess(path, root, lang, f, text, &names, lacks)
        })
        .collect();
    cands.sort_by(|a, b| b.score.cmp(&a.score).then(a.lines.cmp(&b.lines)));

    let mut text = String::new();
    let _ = writeln!(text, "# Rattle readiness for {}\n", file.display());
    let _ = writeln!(
        text,
        "{} functions in {} files. Higher scores port and prove with less effort. The level is where to start; every port can climb later (`rattle-anything explain ladder`).\n",
        cands.len(),
        files.len()
    );
    if cands.is_empty() {
        text.push_str("No Python, TypeScript/JavaScript, Rust, Go or C functions found.\n");
    } else {
        let _ = writeln!(
            text,
            "| Score | Function | Where | Lines | Start at | Notes |"
        );
        let _ = writeln!(text, "| ---: | --- | --- | ---: | --- | --- |");
        for c in cands.iter().take(limit) {
            let _ = writeln!(
                text,
                "| {} | `{}` | {}:{} | {} | {} | {} |",
                c.score,
                c.function,
                c.file,
                c.line,
                c.lines,
                c.start_level,
                c.notes.join("; ")
            );
        }
        if cands.len() > limit {
            let _ = writeln!(
                text,
                "\n{} more not shown (`--limit`).",
                cands.len() - limit
            );
        }
        if let Some(best) = cands.iter().find(|c| c.signature.is_some()) {
            let _ = writeln!(
                text,
                "\nStart with `{}`:\n\n    rattle-anything bridge {} {} --level {}",
                best.function,
                root.join(&best.file).display(),
                best.function,
                best.start_level
            );
        }
    }
    let shown: Vec<(String, Vec<Lack>)> = cands
        .iter()
        .take(limit)
        .map(|c| (c.function.clone(), c.lacks.clone()))
        .collect();
    if let Some(t) = lacks::text(&shown) {
        let _ = write!(
            text,
            "\n## What these use that Rattle lacks\n\nDecide what the port does about it before you start one.\n\n{t}"
        );
    }
    if !blockers.is_empty() {
        text.push_str("\n## Rattle can't take these as they are\n\n");
        for b in &blockers {
            let _ = writeln!(text, "- {}: {}", b.file, b.items.join(", "));
        }
    }
    if !other_langs.is_empty() {
        let mut l: Vec<_> = other_langs.into_iter().collect();
        l.sort();
        let _ = writeln!(
            text,
            "\n{} files aren't analyzed yet. Their functions can still be bridged with --original-cmd and --sig.",
            l.join(", ")
        );
    }
    Ok(Report {
        ok: true,
        json: json!({"candidates": cands.iter().take(limit).collect::<Vec<_>>(), "blockers": blockers}),
        text,
    })
}

fn funcs_in(lang: &str, text: &str) -> Vec<Func> {
    match lang {
        "python" => python_funcs(text),
        "typescript" | "javascript" => brace_funcs(text, &["function "], true),
        "rust" => rust_funcs(text),
        "go" => brace_funcs(text, &["func "], false),
        "c" => c_funcs(text),
        _ => vec![],
    }
}

/// By the line of each function's header.
fn lacks_among(lang: &str, path: &Path, text: &str, funcs: &[Func]) -> Vec<(usize, Vec<Lack>)> {
    let lines: Vec<&str> = text.lines().collect();
    let pieces = funcs
        .iter()
        .map(|f| lacks::Piece {
            name: &f.name,
            // The body may start below the header.
            line: f
                .body
                .lines()
                .next()
                .and_then(|first| (f.line..=lines.len()).find(|n| lines[n - 1].ends_with(first)))
                .unwrap_or(f.line),
            body: &f.body,
        })
        .collect::<Vec<_>>();
    let starts: Vec<usize> = pieces.iter().map(|p| p.line).collect();
    let file = lacks::File::new(lang, path, text, pieces);
    funcs
        .iter()
        .zip(starts)
        .map(|(f, line)| (f.line, file.of(&f.name, line)))
        .filter(|(_, l)| !l.is_empty())
        .collect()
}

/// What a file's functions use that Rattle has nothing for: of one (`Type.method` too), or of all.
pub fn lacks_of(
    lang: &str,
    path: &Path,
    text: &str,
    function: Option<&str>,
) -> Vec<(String, Vec<Lack>)> {
    let funcs = funcs_in(lang, text);
    let lines: Vec<&str> = text.lines().collect();
    let wanted = |f: &Func| match function.map(|n| n.rsplit_once('.').unwrap_or(("", n))) {
        None => true,
        Some(("", name)) => f.name == name,
        Some((ty, name)) => {
            // Its type is in a Go method's own header, or in that of the block around it.
            let header = lines[..f.line].iter().rev().find(|l| {
                let l = l.trim_start();
                (lang == "go" && l.starts_with("func "))
                    || ["class ", "export ", "abstract ", "impl", "trait "]
                        .iter()
                        .any(|w| l.starts_with(w))
            });
            f.name == name && header.is_none_or(|h| source::find_word(h, ty, 0).is_some())
        }
    };
    lacks_among(lang, path, text, &funcs)
        .into_iter()
        .filter_map(|(line, l)| {
            let f = funcs.iter().find(|f| f.line == line)?;
            wanted(f).then(|| (f.name.clone(), l))
        })
        .collect()
}

/// The functions in one file that `bridge --all` tries, in source order: top-level, not methods,
/// tests or `main`. Whether each can be ported is for its signature to say.
pub fn functions_in(lang: &str, text: &str) -> Vec<String> {
    let found = funcs_in(lang, text);
    let lines: Vec<&str> = text.lines().collect();
    let mut found: Vec<Func> = found
        .into_iter()
        .filter(|f| {
            let line = lines.get(f.line - 1).copied().unwrap_or("");
            !f.method
                && f.name != "main"
                && !f.name.starts_with("test")
                && !(lang == "go" && go_test_name(&f.name))
                && !(f.name.starts_with("__") && f.name.ends_with("__"))
                && (lang != "python" || line.starts_with("def "))
                && (lang != "rust" || !line.starts_with(char::is_whitespace))
        })
        .collect();
    found.sort_by_key(|f| f.line);
    let mut names: Vec<String> = Vec::new();
    for f in found {
        if !names.contains(&f.name) {
            names.push(f.name);
        }
    }
    for m in methods_in(lang, text) {
        if !names.contains(&m) {
            names.push(m);
        }
    }
    names
}

/// Methods as `Type.method`: of Python classes, TypeScript classes, Go types and inherent Rust
/// `impl` blocks (a trait's methods, such as `fmt`, are left out). Constructors, dunders and
/// accessors are left out.
fn methods_in(lang: &str, text: &str) -> Vec<String> {
    let mut out = Vec::new();
    match lang {
        "python" => {
            let mut class: Option<String> = None;
            let mut member_indent: Option<usize> = None;
            for line in text.lines() {
                let t = line.trim_start();
                let indent = line.len() - t.len();
                if t.is_empty() || t.starts_with('#') {
                    continue;
                }
                if indent == 0 {
                    class = t.strip_prefix("class ").map(|r| {
                        r.chars()
                            .take_while(|c| *c == '_' || c.is_alphanumeric())
                            .collect()
                    });
                    member_indent = None;
                    continue;
                }
                let Some(c) = &class else { continue };
                let mi = *member_indent.get_or_insert(indent);
                if indent != mi {
                    continue;
                }
                if let Some(r) = t.strip_prefix("def ") {
                    let name: String = r
                        .chars()
                        .take_while(|c| *c == '_' || c.is_alphanumeric())
                        .collect();
                    if !name.starts_with("__") && !name.starts_with("test") {
                        out.push(format!("{c}.{name}"));
                    }
                }
            }
        }
        "rust" | "typescript" | "javascript" => {
            let code = if lang == "rust" {
                source::mask(text)
            } else {
                mask_c_like(text)
            };
            let kw = if lang == "rust" { "impl" } else { "class" };
            let mut from = 0;
            while let Some(at) = source::find_word(&code, kw, from) {
                from = at + kw.len();
                let Some(open) = code[at..].find('{').map(|o| at + o) else {
                    break;
                };
                let head = code[from..open].trim();
                if head.starts_with('<') || (lang == "rust" && head.contains(" for ")) {
                    continue;
                }
                let ty: String = head
                    .chars()
                    .take_while(|c| *c == '_' || c.is_alphanumeric())
                    .collect();
                let Some(close) = source::matching(&code, open) else {
                    break;
                };
                let b = code.as_bytes();
                let mut depth = 0;
                let mut i = open;
                let mut member_start = open + 1;
                while i < close {
                    match b[i] {
                        b'{' => depth += 1,
                        b'}' => {
                            depth -= 1;
                            if depth == 1 {
                                member_start = i + 1;
                            }
                        }
                        b';' if depth == 1 => member_start = i + 1,
                        _ => {}
                    }
                    if depth == 1 && b[i] == b'(' && !ty.is_empty() {
                        let head = code[member_start..i].trim();
                        let words: Vec<&str> = head.split_whitespace().collect();
                        let name = words.last().copied().unwrap_or("");
                        let modifiers = &words[..words.len().saturating_sub(1)];
                        let ok = if lang == "rust" {
                            modifiers.last() == Some(&"fn")
                        } else {
                            !modifiers
                                .iter()
                                .any(|m| matches!(*m, "get" | "set" | "async"))
                                && !name.contains(['=', ':', '.'])
                        };
                        if ok
                            && !name.is_empty()
                            && name.chars().all(|c| c == '_' || c.is_alphanumeric())
                            && name != "constructor"
                            && name != "new"
                            && !name.starts_with("test")
                        {
                            let m = format!("{ty}.{name}");
                            if !out.contains(&m) {
                                out.push(m);
                            }
                        }
                        // Skip the member's parameters, so they aren't read as members.
                        match source::matching(&code, i) {
                            Some(end) if end < close => {
                                i = end;
                                member_start = end + 1;
                            }
                            _ => break,
                        }
                    }
                    i += 1;
                }
                from = close;
            }
        }
        "go" => {
            for f in brace_funcs(text, &["func "], false) {
                if f.method {
                    out.push(f.name);
                }
            }
        }
        _ => {}
    }
    out
}

/// Whether a Go function is one `go test` runs: `TestX`, `BenchmarkX`, `ExampleX`, `FuzzX`.
fn go_test_name(name: &str) -> bool {
    ["Test", "Benchmark", "Example", "Fuzz"].iter().any(|p| {
        name.strip_prefix(p)
            .is_some_and(|r| r.is_empty() || !r.starts_with(|c: char| c.is_lowercase()))
    })
}

/// The type of a Go method's receiver, `c *Counter` → `Counter`, without its pointer star or
/// type parameters.
fn go_receiver_type(receiver: &str) -> String {
    let last = receiver.split_whitespace().last().unwrap_or("");
    last.trim_start_matches('*')
        .chars()
        .take_while(|c| *c == '_' || c.is_alphanumeric())
        .collect()
}

fn rel(p: &Path, root: &Path) -> String {
    p.strip_prefix(root).unwrap_or(p).display().to_string()
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if p.is_dir() {
            if SKIP_DIRS.contains(&name) || name.starts_with("bazel-") || name.starts_with('.') {
                continue;
            }
            walk(&p, out);
        } else if !name.ends_with(".d.ts")
            && !name.contains(".min.")
            && !name.contains(".test.")
            && !name.contains("_test.")
            && !name.starts_with("test_")
        {
            out.push(p);
        }
    }
}

fn line_at(text: &str, at: usize) -> usize {
    text[..at].matches('\n').count() + 1
}

fn python_funcs(text: &str) -> Vec<Func> {
    let mut out = Vec::new();
    let lines: Vec<&str> = text.lines().collect();
    let mut class_indent: Option<usize> = None;
    for (i, l) in lines.iter().enumerate() {
        let indent = l.len() - l.trim_start().len();
        let t = l.trim_start();
        if let Some(ci) = class_indent
            && indent <= ci
            && !t.is_empty()
        {
            class_indent = None;
        }
        if t.starts_with("class ") {
            class_indent = Some(indent);
            continue;
        }
        let Some(rest) = t
            .strip_prefix("def ")
            .or_else(|| t.strip_prefix("async def "))
        else {
            continue;
        };
        let name: String = rest
            .chars()
            .take_while(|c| *c == '_' || c.is_alphanumeric())
            .collect();
        let mut body = String::new();
        // A signature may go over several lines, its last one, `) -> int:`, at the def's indent.
        let mut open = 0i32;
        let mut first = i + 1;
        for (k, l2) in lines[i..].iter().enumerate() {
            let code = l2.split('#').next().unwrap_or("");
            open += code.matches(['(', '[']).count() as i32;
            open -= code.matches([')', ']']).count() as i32;
            if open <= 0 {
                first = i + k + 1;
                break;
            }
        }
        for l2 in &lines[first..] {
            let ind2 = l2.len() - l2.trim_start().len();
            if !l2.trim().is_empty() && ind2 <= indent {
                break;
            }
            body.push_str(l2);
            body.push('\n');
        }
        out.push(Func {
            name,
            line: i + 1,
            body,
            method: class_indent.is_some(),
        });
    }
    out
}

fn brace_funcs(text: &str, keywords: &[&str], arrows: bool) -> Vec<Func> {
    let code = mask_c_like(text);
    let mut out = Vec::new();
    let mut starts: Vec<(usize, String)> = Vec::new();
    for kw in keywords {
        let mut from = 0;
        while let Some(off) = code[from..].find(kw) {
            let at = from + off;
            from = at + kw.len();
            if at > 0 && source::is_ident_byte(code.as_bytes()[at - 1]) {
                continue;
            }
            let mut rest = code[at + kw.len()..].trim_start();
            let mut ty = String::new();
            if rest.starts_with('(') {
                // A Go method, `func (r *T) name(`, named `T.name`.
                let Some(close) = rest.find(')') else {
                    continue;
                };
                ty = go_receiver_type(&rest[1..close]);
                rest = rest[close + 1..].trim_start();
            }
            let mut name: String = rest
                .chars()
                .take_while(|c| *c == '_' || *c == '$' || c.is_alphanumeric())
                .collect();
            if !ty.is_empty() && !name.is_empty() {
                name = format!("{ty}.{name}");
            }
            if !name.is_empty() {
                starts.push((at, name));
            }
        }
    }
    if arrows {
        for prefix in ["const ", "let "] {
            let mut from = 0;
            while let Some(off) = code[from..].find(prefix) {
                let at = from + off;
                from = at + prefix.len();
                let rest = &code[at + prefix.len()..];
                let name: String = rest
                    .chars()
                    .take_while(|c| *c == '_' || *c == '$' || c.is_alphanumeric())
                    .collect();
                let after = rest[name.len()..].trim_start();
                let after = after
                    .strip_prefix('=')
                    .map(|a| a.trim_start())
                    .unwrap_or("");
                let after = after
                    .strip_prefix("async")
                    .map(|a| a.trim_start())
                    .unwrap_or(after);
                if !name.is_empty() && after.starts_with('(') {
                    let line_end = after.find('\n').unwrap_or(after.len());
                    if after[..line_end].contains("=>") || after.contains(") =>") {
                        starts.push((at, name));
                    }
                }
            }
        }
    }
    for (at, name) in starts {
        let Some(open_rel) = code[at..].find('{') else {
            continue;
        };
        let open = at + open_rel;
        let Some(close) = source::matching(&code, open) else {
            continue;
        };
        out.push(Func {
            line: line_at(text, at),
            body: text[open..=close].to_string(),
            method: name.contains('.'),
            name,
        });
    }
    out
}

/// C function definitions: a `{` at the top level whose text before it ends with `name(...)`.
fn c_funcs(text: &str) -> Vec<Func> {
    let code = mask_c_like(text);
    let b = code.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut stmt_start = 0;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'{' if depth == 0 => {
                let head = code[stmt_start..i].trim_end();
                if head.ends_with(')') {
                    if let Some(open) = head.rfind('(') {
                        let name: String = head[..open]
                            .trim_end()
                            .chars()
                            .rev()
                            .take_while(|c| c.is_alphanumeric() || *c == '_')
                            .collect::<String>()
                            .chars()
                            .rev()
                            .collect();
                        let keyword = matches!(
                            name.as_str(),
                            "if" | "while" | "for" | "switch" | "return" | "sizeof"
                        );
                        if let (false, false, Some(close)) =
                            (name.is_empty(), keyword, source::matching(&code, i))
                        {
                            out.push(Func {
                                name,
                                line: line_at(
                                    text,
                                    stmt_start
                                        + (code[stmt_start..].len()
                                            - code[stmt_start..].trim_start().len()),
                                ),
                                body: text[i..=close].to_string(),
                                method: false,
                            });
                            i = close + 1;
                            stmt_start = i;
                            continue;
                        }
                    }
                }
                depth += 1;
            }
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    stmt_start = i + 1;
                }
            }
            b';' if depth == 0 => stmt_start = i + 1,
            b'#' if depth == 0 => {
                // A preprocessor line ends a declaration.
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                stmt_start = i;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// Masks strings ('..', "..", `..`) and comments in C-like languages, keeping byte offsets.
pub fn mask_c_like(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = b.to_vec();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                out[i] = b' ';
                i += 1;
            }
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            let end = src[i + 2..]
                .find("*/")
                .map(|e| i + 2 + e + 2)
                .unwrap_or(b.len());
            for x in out.iter_mut().take(end).skip(i) {
                if *x != b'\n' {
                    *x = b' ';
                }
            }
            i = end;
        } else if c == b'"' || c == b'\'' || c == b'`' {
            let q = c;
            let mut j = i + 1;
            while j < b.len() && b[j] != q {
                if b[j] == b'\\' {
                    j += 1;
                }
                if q != b'`' && j < b.len() && b[j] == b'\n' {
                    break;
                }
                j += 1;
            }
            for x in out.iter_mut().take(j.min(b.len())).skip(i + 1) {
                if *x != b'\n' {
                    *x = b' ';
                }
            }
            i = j + 1;
        } else {
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| src.to_string())
}

fn rust_funcs(text: &str) -> Vec<Func> {
    let code = source::mask(text);
    let mut out = Vec::new();
    let mut from = 0;
    let impl_ranges = impl_blocks(&code);
    while let Some(at) = source::find_word(&code, "fn", from) {
        from = at + 2;
        let name: String = code[at + 2..]
            .trim_start()
            .chars()
            .take_while(|c| *c == '_' || c.is_alphanumeric())
            .collect();
        if name.is_empty() {
            continue;
        }
        if let Some(f) = source::find_fn(&text[at..], &name) {
            let body = text[at + f.body_open..=at + f.body_close].to_string();
            let method = impl_ranges.iter().any(|(a, b)| at > *a && at < *b)
                || code[at..at + f.header_end].contains("self");
            out.push(Func {
                name,
                line: line_at(text, at),
                body,
                method,
            });
            from = at + f.body_open;
        }
    }
    out
}

fn impl_blocks(code: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = source::find_word(code, "impl", from) {
        from = at + 4;
        if let Some(open_rel) = code[at..].find('{') {
            let open = at + open_rel;
            if let Some(close) = source::matching(code, open) {
                out.push((open, close));
            }
        }
    }
    out
}

fn rust_blockers(text: &str) -> Vec<String> {
    let code = source::mask(text);
    let mut out = Vec::new();
    for (pat, why) in [
        ("static mut ", "`static mut`"),
        ("union ", "`union`"),
        ("repr(packed", "`repr(packed)`"),
        ("asm!(", "`asm!` (Rattle has `asm fn` instead)"),
        ("include_bytes!", "`include_bytes!`"),
        ("core::arch", "`core::arch`"),
        ("#[proc_macro", "procedural macros"),
    ] {
        if code.contains(pat) {
            out.push(why.to_string());
        }
    }
    // Derives from procedural macros, such as serde's.
    let derives: Vec<&str> = code
        .lines()
        .filter(|l| l.trim_start().starts_with("#[derive("))
        .collect();
    for derive in ["Serialize", "Deserialize", "Parser", "Error"] {
        if derives
            .iter()
            .any(|l| l.split(['(', ',', ')']).any(|w| w.trim() == derive))
        {
            out.push(format!("`#[derive({derive})]` (a procedural macro)"));
        }
    }
    out
}

fn assess(
    path: &Path,
    root: &Path,
    lang: &str,
    f: &Func,
    text: &str,
    names: &HashSet<String>,
    lacks: Vec<Lack>,
) -> Candidate {
    let body = &f.body;
    let mut notes = Vec::new();
    let mut score: i32 = 100;
    let signature = sig::infer(lang, text, &f.name, &[])
        .ok()
        .map(|i| i.sig.to_string());
    if !lacks.is_empty() {
        score -= (lacks.len() as i32 * 20).min(50);
        let whats: Vec<&str> = lacks.iter().map(|l| l.what.as_str()).collect();
        notes.push(format!("**Rattle lacks** {}", whats.join(", ")));
    }
    if signature.is_none() {
        score -= 25;
        notes.push("needs --sig (untyped or unsupported types)".into());
    }
    if f.method {
        score -= 10;
        notes.push("a method: bridge it as `Type.method` (Python, TypeScript, Rust, Go)".into());
    }
    let has = |pats: &[&str]| pats.iter().any(|p| body.contains(p));
    let io = has(&[
        "print(",
        "println!",
        "console.",
        "open(",
        "fs.",
        "std::fs",
        "fetch(",
        "requests.",
        "input(",
        "fmt.Print",
        "os.",
        "process.",
        "File::",
        "printf(",
        "fopen(",
        "puts(",
        "scanf(",
    ]);
    if io {
        score -= 25;
        notes.push(
            "does IO: start in the Rust dialect, then model the IO (see rattle/tests/programs/cat)"
                .into(),
        );
    }
    if lang == "c" && has(&["malloc(", "free(", "realloc("]) {
        score -= 15;
        notes.push("manages memory by hand: use Vec or Box in the port".into());
    }
    let unsafe_code = lang == "rust" && has(&["unsafe", "*const ", "*mut ", "transmute"]);
    if unsafe_code {
        score -= 40;
        notes.push("raw pointers or unsafe: a proof by hand (BY_HAND.md)".into());
    }
    let floats = has(&[
        "float",
        "f64",
        "f32",
        "parseFloat",
        "Math.sqrt",
        "Math.pow",
        "math.sqrt",
        "math.pow",
        ".0 ",
        ".5",
    ]);
    if floats {
        score -= 10;
        notes.push("floats: each operation owes a not-NaN proof".into());
    }
    let calls: Vec<&String> = names
        .iter()
        .filter(|n| *n != &f.name && body.contains(&format!("{n}(")))
        .collect();
    let leaf = calls.is_empty();
    if !leaf {
        score -= 10;
        notes.push(format!("calls {} other project function(s)", calls.len()));
    }
    let recursive = body.contains(&format!("{}(", f.name));
    if recursive {
        score -= 8;
        notes.push("recursive: a total port needs a measure".into());
    }
    let loops = ["for ", "while ", "loop {"]
        .iter()
        .map(|k| body.matches(k).count())
        .sum::<usize>();
    if loops > 0 {
        score -= (loops as i32 * 3).min(12);
        notes.push(format!("{loops} loop(s): each needs an invariant"));
    }
    if has(&[
        "lambda", ".map(", ".filter(", ".reduce(", "=>", ".iter()", ".fold(",
    ]) {
        score -= 6;
        notes.push("closures or iterator chains: rewrite as loops to prove".into());
    }
    if has(&["dict", "{}", "HashMap", "new Map", "map["]) {
        score -= 4;
        notes.push("maps: use the `with_maps` lemmas".into());
    }
    if has(&["raise ", "throw ", "panic!", ".unwrap()", ".expect("]) {
        score -= 6;
        notes.push(
            "fails on some inputs: a panic-free port returns Option/Result or `requires` them away"
                .into(),
        );
    }
    if lang == "python"
        && has(&["len(", "[::", ".upper(", ".lower("])
        && has(&["str", "text", "s["])
    {
        notes.push("strings: Python counts code points, Rattle bytes".into());
    }
    if matches!(lang, "typescript" | "javascript") && has(&[" / ", "Math.floor", "Math.round"]) {
        notes.push("JS division is on doubles: port `Math.floor(a / b)` as integer division with care for negatives".into());
    }
    if lang == "python" && has(&["eval(", "getattr(", "**kwargs", "*args", "isinstance("]) {
        score -= 15;
        notes.push("dynamic Python: pin down the types first".into());
    }
    let lines = body.lines().count();
    score -= (lines as i32 / 6).min(20);
    let score = score.clamp(0, 100);
    let start_level = if io || unsafe_code {
        "safe"
    } else if floats || !leaf {
        "panic-free"
    } else if score >= 70 && lines <= 40 {
        "correct"
    } else {
        "total"
    };
    Candidate {
        function: f.name.clone(),
        file: rel(path, root),
        line: f.line,
        lang: lang.to_string(),
        lines,
        score,
        start_level: start_level.into(),
        signature,
        notes,
        lacks,
        leaf,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn functions_for_bridge_all() {
        let py = "def a(x: int) -> int:\n    def inner(y):\n        return y\n    return x\n\nclass C:\n    def m(self): pass\n\ndef test_a(): pass\ndef __dunder__(): pass\ndef b() -> None: pass\n";
        assert_eq!(functions_in("python", py), vec!["a", "b", "C.m"]);
        let rs = "fn one() {}\nimpl S { fn m(&self) {} }\nfn main() {}\nmod tests {\n    fn helper() {}\n}\n";
        assert_eq!(functions_in("rust", rs), vec!["one", "S.m"]);
        let ts = "export class R {\n  constructor(public w: number) {}\n  area(): number { return f(this.w); }\n  static sq(n: number): number { return n * n; }\n  get big(): boolean { return true; }\n}\n";
        assert_eq!(functions_in("typescript", ts), vec!["R.area", "R.sq"]);
        let go = "package t\n\ntype T struct{ N int }\n\nfunc (t *T) Add(k int) int { t.N += k; return t.N }\nfunc Free(x int) int { return x }\nfunc TestFree(t *testing.T) {}\n";
        assert_eq!(functions_in("go", go), ["Free", "T.Add"]);
        // An `impl Trait` return type isn't an impl block, and its parameters aren't members.
        let rs = "fn bigrams(s: &str) -> impl Iterator<Item = (char, char)> + '_ {\n    s.chars().zip(s.chars().skip(1))\n}\npub fn f(a: i32) -> i32 { a }\n";
        assert_eq!(functions_in("rust", rs), ["bigrams", "f"]);
    }

    #[test]
    fn python_functions_and_methods() {
        let src = "def a(x: int) -> int:\n    return x + 1\n\nclass C:\n    def m(self):\n        pass\n\ndef b(xs: list[int]) -> int:\n    total = 0\n    for x in xs:\n        total += a(x)\n    return total\n";
        let f = python_funcs(src);
        let names: Vec<_> = f.iter().map(|x| (x.name.as_str(), x.method)).collect();
        assert_eq!(names, vec![("a", false), ("m", true), ("b", false)]);
        assert!(f[2].body.contains("for x in xs"));
    }

    #[test]
    fn ts_functions() {
        let src = "export function hasAt(text: string): boolean {\n  return text.includes('{');\n}\nconst add = (a: number, b: number): number => { return a + b; };\n";
        let f = brace_funcs(src, &["function "], true);
        let names: Vec<_> = f.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, vec!["hasAt", "add"]);
    }
}
