//! `lint`: Rattle traps that a build reports late, obscurely, or never, found by reading the
//! port, its specs and its BUILD file. Most rules come from the "Messages and open goals" and
//! "Rust habits that fail" sections of Rattle's own `rattle` skill.

use crate::check::Report;
use crate::project::{Level, Project};
use crate::source::{self, find_word, is_ident_byte, mask};
use anyhow::Result;
use serde::Serialize;
use serde_json::json;
use std::fmt::Write;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Info,
    Warn,
    Error,
}

#[derive(Clone, Debug, Serialize)]
pub struct Finding {
    pub rule: &'static str,
    pub severity: Severity,
    pub file: String,
    pub line: usize,
    pub message: String,
}

pub struct Rule {
    pub id: &'static str,
    pub severity: Severity,
    pub summary: &'static str,
}

pub const RULES: &[Rule] = &[
    Rule {
        id: "RA001",
        severity: Severity::Error,
        summary: "A name in a clause's pattern binds a fresh variable: `Some LIMIT ↦` matches any Some. Write `Some k ↦ k ≡ types.LIMIT`.",
    },
    Rule {
        id: "RA002",
        severity: Severity::Error,
        summary: "An impossible `requires` makes every claim provable.",
    },
    Rule {
        id: "RA003",
        severity: Severity::Error,
        summary: "Rust syntax in a clause, which is AnTT: `length xs.now`, `≡`, `≢`, `max a b`, `get_elem? xs.now i`.",
    },
    Rule {
        id: "RA004",
        severity: Severity::Warn,
        summary: "A `&` parameter in a clause without `.now` (or `.old`/`.new` for `&mut`).",
    },
    Rule {
        id: "RA005",
        severity: Severity::Info,
        summary: "No `#![targets(\"x86_64-linux\")]`: every goal must also hold for a 32-bit usize.",
    },
    Rule {
        id: "RA006",
        severity: Severity::Error,
        summary: "Printing needs `#[unconfined]`, which then rules out an `ensures` and `#[total]`.",
    },
    Rule {
        id: "RA007",
        severity: Severity::Error,
        summary: "`Box<dyn S>` is linear: write `Box<dyn S + Drop>`.",
    },
    Rule {
        id: "RA008",
        severity: Severity::Warn,
        summary: "A struct or enum is linear unless it derives Drop or Copy: it can't go out of scope.",
    },
    Rule {
        id: "RA009",
        severity: Severity::Warn,
        summary: "A spec defined with plain `pub` is opaque outside its file: write `abbrev pub`.",
    },
    Rule {
        id: "RA010",
        severity: Severity::Info,
        summary: "`-` on ℕ stops at 0 in a clause, so `a - b` may not mean what the code computes.",
    },
    Rule {
        id: "RA011",
        severity: Severity::Warn,
        summary: "Iterator adapters and closures in checked code are hard to prove: use a `for` loop with an invariant.",
    },
    Rule {
        id: "RA012",
        severity: Severity::Error,
        summary: "A build file, or the harness, isn't the one the tool generates, so it could skip proofs, add axioms or misreport.",
    },
    Rule {
        id: "RA013",
        severity: Severity::Error,
        summary: "A foreign function's contract is taken as an axiom, and no theorem covers it.",
    },
    Rule {
        id: "RA014",
        severity: Severity::Error,
        summary: "An `axiom` in specs or proofs is assumed without proof.",
    },
    Rule {
        id: "RA015",
        severity: Severity::Error,
        summary: "`panics_only_if { ⊤ }` or `total_if { ⊥ }` gives up the mark that the level claims.",
    },
    Rule {
        id: "RA016",
        severity: Severity::Info,
        summary: "An unlabeled `while` or `loop`: its invariant's name follows the condition's first variable. A label (`'scan: while`) keeps it stable.",
    },
    Rule {
        id: "RA017",
        severity: Severity::Info,
        summary: "An untyped `let mut i = 0` may be an i32. Give the type (`0usize`).",
    },
    Rule {
        id: "RA018",
        severity: Severity::Error,
        summary: "The scaffold's `todo!()` is still in the port.",
    },
    Rule {
        id: "RA019",
        severity: Severity::Info,
        summary: "Arithmetic on f64 owes a proof that no NaN appears, and the default tactic doesn't know floats.",
    },
    Rule {
        id: "RA020",
        severity: Severity::Warn,
        summary: "`dyn`, `Cell` and `RefCell` are hard to prove things about: use generics and `&mut`.",
    },
    Rule {
        id: "RA021",
        severity: Severity::Error,
        summary: "A clause names `specs.NAME`, but no file in specs/ defines `NAME` (is it still commented out?).",
    },
];

pub fn rule(id: &str) -> Option<&'static Rule> {
    RULES.iter().find(|r| r.id == id)
}

fn line_of(text: &str, at: usize) -> usize {
    text[..at.min(text.len())].matches('\n').count() + 1
}

struct Ctx<'a> {
    findings: Vec<Finding>,
    file: String,
    text: &'a str,
}

impl Ctx<'_> {
    fn add(&mut self, id: &'static str, at: usize, message: impl Into<String>) {
        let r = rule(id).expect("known rule");
        self.findings.push(Finding {
            rule: id,
            severity: r.severity,
            file: self.file.clone(),
            line: line_of(self.text, at),
            message: message.into(),
        });
    }
}

pub fn lint_project(project: &Project) -> Result<Vec<Finding>> {
    let mut all = Vec::new();
    let dir = &project.dir;
    let level = project.manifest.level;
    for f in files_under(&dir.join("src")) {
        let text = std::fs::read_to_string(&f)?;
        let rel = rel(&f, dir);
        let is_rt = f.extension().is_some_and(|e| e == "rt");
        all.extend(lint_source(&rel, &text, is_rt, level));
    }
    for sub in ["specs", "proofs", "lemmas"] {
        for f in files_under(&dir.join(sub)) {
            if f.extension().is_some_and(|e| e == "antt") {
                let text = std::fs::read_to_string(&f)?;
                all.extend(lint_antt(&rel(&f, dir), &text, sub == "specs"));
            }
        }
    }
    all.extend(undefined_specs(dir)?);
    all.extend(lint_generated(project)?);
    all.sort_by(|a, b| {
        b.severity
            .cmp(&a.severity)
            .then(a.file.cmp(&b.file))
            .then(a.line.cmp(&b.line))
    });
    Ok(all)
}

/// Every `specs.NAME` that a `.rt` file's clauses use, against the names that specs/ defines.
/// `specs.M.x` counts as defined when specs/ has a module `M` (a file or a folder).
pub fn undefined_specs(dir: &Path) -> Result<Vec<Finding>> {
    let mut defined = std::collections::HashSet::new();
    let mut modules = std::collections::HashSet::new();
    for f in files_under(&dir.join("specs")) {
        if f.extension().is_some_and(|e| e == "antt") {
            if let Some(stem) = f.file_stem() {
                modules.insert(stem.to_string_lossy().to_string());
            }
            let text = std::fs::read_to_string(&f)?;
            defined.extend(text.lines().filter_map(defined_name));
            defined.extend(passed_on(&text));
        }
    }
    for d in std::fs::read_dir(dir.join("specs"))
        .into_iter()
        .flatten()
        .flatten()
    {
        if d.path().is_dir() {
            modules.insert(d.file_name().to_string_lossy().to_string());
        }
    }
    let mut out = Vec::new();
    for f in files_under(&dir.join("src")) {
        if f.extension().is_none_or(|e| e != "rt") {
            continue;
        }
        let text = std::fs::read_to_string(&f)?;
        let code = mask(&text);
        let mut seen = std::collections::HashSet::new();
        let mut from = 0;
        while let Some(at) = find_word(&code, "specs", from) {
            from = at + 5;
            if code.as_bytes().get(at + 5) != Some(&b'.')
                || (at > 0 && code.as_bytes()[at - 1] == b'.')
            {
                continue;
            }
            let name: String = code[at + 6..]
                .chars()
                .take_while(|c| !c.is_whitespace() && !"(){}[],;.".contains(*c))
                .collect();
            if name.is_empty() || defined.contains(&name) || modules.contains(&name) {
                continue;
            }
            if seen.insert(name.clone()) {
                out.push(Finding {
                    rule: "RA021",
                    severity: Severity::Error,
                    file: rel(&f, dir),
                    line: line_of(&text, at),
                    message: format!(
                        "`specs.{name}` isn't defined in specs/: write `abbrev pub {name} : ..` there (or uncomment the scaffold's)"
                    ),
                });
            }
        }
    }
    Ok(out)
}

/// The name a line of AnTT defines at the top of a file or module: `abbrev pub f : ..`,
/// `unfoldable pub f : ..`, `pub f : ..`, `f : ..`, `pub data T`, `pub from M use x as f`,
/// `pub use M as f`.
fn defined_name(line: &str) -> Option<String> {
    if line.starts_with("--") || line.starts_with(' ') || line.starts_with('\t') {
        return None;
    }
    let mut rest = line.trim_end();
    for p in [
        "abbrev ",
        "unfoldable ",
        "pub ",
        "opaque ",
        "data ",
        "record ",
        "ruleset ",
    ] {
        rest = rest.strip_prefix(p).unwrap_or(rest);
        rest = rest.strip_prefix("pub ").unwrap_or(rest);
    }
    if let Some(alias) = rest.rsplit_once(" as ")
        && (rest.starts_with("from ") || rest.starts_with("use "))
    {
        return Some(alias.1.trim().to_string());
    }
    if rest.starts_with("from ") || rest.starts_with("use ") || rest.starts_with("mod ") {
        return None;
    }
    let name: String = rest
        .chars()
        .take_while(|c| !c.is_whitespace() && *c != ':' && *c != '{')
        .collect();
    let after = rest[name.len()..].trim_start();
    if name.is_empty()
        || !(after.starts_with(':')
            || after.starts_with('{')
            || after.is_empty()
            || after.starts_with("where")
            || after.starts_with('='))
    {
        return None;
    }
    Some(name)
}

/// The names that a file of AnTT passes on from other modules: `a` and `c` in `pub from M use a, b as c`,
/// whose list can go on over the next lines.
fn passed_on(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        let statement = line.strip_prefix("unfoldable ").unwrap_or(line);
        let Some(statement) = statement.strip_prefix("pub from ") else {
            continue;
        };
        let mut statement = statement.to_string();
        while let Some(more) = lines.next_if(|l| l.starts_with([' ', '\t'])) {
            statement.push(' ');
            statement.push_str(more.trim());
        }
        let Some((_, names)) = statement.split_once(" use ") else {
            continue;
        };
        for name in names.split(',') {
            let name = name.rsplit_once(" as ").map_or(name, |(_, alias)| alias);
            if !name.trim().is_empty() {
                out.push(name.trim().to_string());
            }
        }
    }
    out
}

fn rel(p: &Path, base: &Path) -> String {
    p.strip_prefix(base).unwrap_or(p).display().to_string()
}

pub fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return out;
    };
    let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            out.extend(files_under(&p));
        } else {
            out.push(p);
        }
    }
    out
}

/// All functions in a file, by name, in order.
fn functions(text: &str) -> Vec<(String, source::FnItem)> {
    let code = mask(text);
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = find_word(&code, "fn", from) {
        from = at + 2;
        let rest = code[at + 2..].trim_start();
        let name: String = rest
            .chars()
            .take_while(|c| *c == '_' || c.is_alphanumeric())
            .collect();
        if name.is_empty() {
            continue;
        }
        // Search from this `fn`, so methods with the same name in other impls are found too.
        if let Some(mut f) = source::find_fn(&text[at..], &name) {
            for x in [
                &mut f.item_start,
                &mut f.fn_start,
                &mut f.header_end,
                &mut f.body_open,
                &mut f.body_close,
            ] {
                *x += at;
            }
            for c in &mut f.clauses {
                c.start += at;
                c.end += at;
            }
            // Attributes above `fn` are outside the slice: find them in the whole file.
            if let Some(full) = source::find_fn(text, &name).filter(|g| g.fn_start == f.fn_start) {
                f.attributes = full.attributes;
                f.item_start = full.item_start;
            } else {
                f.attributes = attrs_before(text, at);
            }
            from = f.body_open;
            out.push((name, f));
        }
    }
    out
}

fn attrs_before(text: &str, at: usize) -> Vec<String> {
    let start = text[..at].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let mut attrs = Vec::new();
    let mut cursor = start;
    // The line of `fn` itself, then lines above that start with `#[`.
    let same = &text[start..at];
    for part in same.split("#[").skip(1) {
        attrs.push(format!("#[{}", part.split(']').next().unwrap_or("")) + "]");
    }
    while cursor > 0 {
        let prev_start = text[..cursor - 1].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let line = text[prev_start..cursor - 1].trim();
        if line.starts_with("#[") {
            attrs.push(line.to_string());
        } else if !line.starts_with("///") {
            break;
        }
        cursor = prev_start;
    }
    attrs
}

pub fn lint_source(file: &str, text: &str, is_rt: bool, level: Level) -> Vec<Finding> {
    let mut cx = Ctx {
        findings: vec![],
        file: file.to_string(),
        text,
    };
    let code = mask(text);
    let inner = source::inner_attrs(text);
    let rust_dialect = !is_rt || inner.iter().any(|a| a.contains("dialect(Rust)"));
    let crate_total = inner
        .iter()
        .any(|a| a == "#![total]" || a.starts_with("#![total("));
    let crate_never_panics = inner.iter().any(|a| a == "#![never_panics]");
    let crate_unconfined = inner.iter().any(|a| a == "#![unconfined]");

    if let Some(at) = code.find("todo!(").or_else(|| code.find("unimplemented!(")) {
        cx.add("RA018", at, "the port still has the scaffold's placeholder");
    }
    if rust_dialect {
        return cx.findings;
    }
    if file.ends_with("lib.rt") && !inner.iter().any(|a| a.contains("targets(")) {
        cx.add(
            "RA005",
            0,
            "add #![targets(\"x86_64-linux\")] at the top of lib.rt",
        );
    }
    for word in ["extern \"C\"", "extern \"Rust\"", "extern \"system\""] {
        let mut from = 0;
        while let Some(off) = text[from..].find(word) {
            let at = from + off;
            if code.as_bytes()[at] == b'e' {
                cx.add(
                    "RA013",
                    at,
                    format!("an {word} block: its functions' contracts are axioms"),
                );
            }
            from = at + word.len();
        }
    }
    // Box<dyn X> without + Drop.
    let mut from = 0;
    while let Some(off) = code[from..].find("dyn ") {
        let at = from + off;
        from = at + 4;
        let end = code[at..]
            .find(['>', ')', ',', '{', ';'])
            .map(|e| at + e)
            .unwrap_or(code.len());
        let ty = &code[at..end];
        if code[..at].trim_end().ends_with("Box<") && !ty.contains("Drop") {
            cx.add(
                "RA007",
                at,
                format!("`Box<{}>` can't be dropped: add `+ Drop`", ty.trim()),
            );
        } else {
            cx.add(
                "RA020",
                at,
                "a `dyn` loses totality and its trait's ghost members",
            );
        }
    }
    for word in ["Cell<", "RefCell<"] {
        if let Some(at) = code.find(word) {
            cx.add(
                "RA020",
                at,
                format!(
                    "contracts don't see inside a `{}`",
                    word.trim_end_matches('<')
                ),
            );
        }
    }
    // Structs and enums without Drop or Copy.
    for kw in ["struct", "enum"] {
        let mut from = 0;
        while let Some(at) = find_word(&code, kw, from) {
            from = at + kw.len();
            let rest = code[from..].trim_start();
            let name: String = rest
                .chars()
                .take_while(|c| *c == '_' || c.is_alphanumeric())
                .collect();
            if name.is_empty() {
                continue;
            }
            let attrs = attrs_before(text, at);
            let derives_drop = attrs
                .iter()
                .any(|a| a.contains("derive(") && (a.contains("Drop") || a.contains("Copy")));
            let has_impl = code.contains(&format!("impl Drop for {name}"))
                || code.contains(&format!("impl Copy for {name}"));
            if !derives_drop && !has_impl {
                cx.add("RA008", at, format!("`{kw} {name}` is linear: add #[derive(Drop)] unless every value is consumed on purpose"));
            }
        }
    }
    for (name, f) in functions(text) {
        let total = (f.has_attr("total") || crate_total) && !f.has_attr("partial");
        let checked = total || f.has_attr("never_panics") || crate_never_panics;
        let unconfined = f.has_attr("unconfined") || crate_unconfined;
        let body = &code[f.body_open..=f.body_close];
        for m in ["println!", "print!", "eprintln!", "eprint!"] {
            if let Some(off) =
                find_word(body, m.trim_end_matches('!'), 0).filter(|o| body[*o..].starts_with(m))
            {
                if !unconfined {
                    cx.add(
                        "RA006",
                        f.body_open + off,
                        format!("`{name}` prints, so it needs #[unconfined]"),
                    );
                }
                break;
            }
        }
        if checked {
            for m in [
                ".map(",
                ".filter(",
                ".fold(",
                ".count()",
                ".sum()",
                ".sum::<",
                ".collect",
                ".zip(",
                ".any(",
                ".all(",
                ".for_each(",
            ] {
                if let Some(off) = body.find(m) {
                    cx.add("RA011", f.body_open + off, format!("`{m}` in `{name}`: an adapter's contract is a relation that the tactic can't fold"));
                    break;
                }
            }
        }
        if total {
            for kw in ["while", "loop"] {
                let mut from = 0;
                while let Some(off) = find_word(body, kw, from) {
                    from = off + kw.len();
                    let before = body[..off].trim_end();
                    if !before.ends_with(':') {
                        cx.add(
                            "RA016",
                            f.body_open + off,
                            format!(
                                "label this `{kw}` in `{name}` so its invariant keeps its name"
                            ),
                        );
                    }
                }
            }
        }
        let mut from = 0;
        while let Some(off) = body[from..].find("let mut ") {
            let at = from + off;
            from = at + 8;
            let stmt_end = body[at..].find(';').map(|e| at + e).unwrap_or(body.len());
            let stmt = &body[at..stmt_end];
            if let Some((lhs, rhs)) = stmt.split_once('=')
                && !lhs.contains(':')
                && !rhs.trim().is_empty()
                && rhs.trim().chars().all(|c| c.is_ascii_digit())
            {
                cx.add(
                    "RA017",
                    f.body_open + at,
                    format!("type `{}` (it may be inferred as i32)", stmt.trim()),
                );
            }
        }
        if body.contains("f64")
            || f.header_end > f.fn_start && code[f.fn_start..f.header_end].contains("f64")
        {
            cx.add("RA019", f.fn_start, format!("`{name}` works on f64"));
        }
        // Clauses.
        let params = param_list(&code[f.fn_start..f.header_end]);
        for c in &f.clauses {
            check_clause(&mut cx, c, &params, level);
        }
        // Weakened marks.
        let _ = name;
    }
    cx.findings
}

fn param_list(header: &str) -> Vec<(String, bool)> {
    let Some(open) = header.find('(') else {
        return vec![];
    };
    let Some(close) = source::matching(header, open) else {
        return vec![];
    };
    crate::sig::split_top(&header[open + 1..close], ',')
        .into_iter()
        .filter_map(|p| {
            let (n, t) = p.split_once(':')?;
            let n = n.trim().trim_start_matches("mut ").trim().to_string();
            Some((n, t.trim().starts_with('&')))
        })
        .collect()
}

fn check_clause(cx: &mut Ctx, c: &source::Clause, params: &[(String, bool)], level: Level) {
    let body = c.body.as_str();
    let body_at = c.start + cx.text[c.start..c.end].find('{').unwrap_or(0) + 1;
    let compact: String = body.split_whitespace().collect::<Vec<_>>().join(" ");
    if c.keyword == "requires"
        && ["⊥", "false ≡ true", "true ≡ false", "0 ≡ 1", "1 ≡ 0"].contains(&compact.as_str())
    {
        cx.add(
            "RA002",
            c.start,
            format!("`requires {{ {compact} }}` can never hold, so the function proves anything"),
        );
    }
    if c.keyword == "panics_only_if" && compact == "⊤" && level >= Level::PanicFree {
        cx.add(
            "RA015",
            c.start,
            "`panics_only_if { ⊤ }` allows a panic anywhere",
        );
    }
    if c.keyword == "total_if" && compact == "⊥" && level >= Level::Total {
        cx.add("RA015", c.start, "`total_if { ⊥ }` gives up totality");
    }
    // Pattern binders that look like constants.
    let mut from = 0;
    while let Some(off) = body[from..].find('↦') {
        let at = from + off;
        from = at + '↦'.len_utf8();
        let before = body[..at].trim_end();
        let word: String = before
            .chars()
            .rev()
            .take_while(|c| *c == '_' || c.is_alphanumeric())
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        if word.len() > 1
            && word
                .chars()
                .all(|c| c.is_ascii_uppercase() || c == '_' || c.is_ascii_digit())
            && word.chars().any(|c| c.is_ascii_uppercase())
        {
            cx.add("RA001", body_at + at, format!("`{word} ↦` binds a new variable named {word}; it doesn't compare with the constant"));
        }
    }
    for (pat, fix) in [
        (".len()", "length x.now"),
        (" == ", "≡"),
        (" != ", "≢"),
        (".is_empty()", "length x.now ≡ 0"),
        ("::", "a `.` path, like types.E.A"),
    ] {
        if let Some(off) = body.find(pat) {
            cx.add(
                "RA003",
                body_at + off,
                format!("`{}` in a clause: write {fix}", pat.trim()),
            );
        }
    }
    for f in ["max(", "min(", "length(", "abs("] {
        if let Some(off) = find_call(body, f) {
            cx.add(
                "RA003",
                body_at + off,
                format!(
                    "`{f}..)` in a clause: AnTT applies functions without parentheses (`{} a b`)",
                    f.trim_end_matches('(')
                ),
            );
        }
    }
    // xs[i]
    let b = body.as_bytes();
    for i in 1..b.len() {
        if b[i] == b'[' && (is_ident_byte(b[i - 1]) || b[i - 1] == b')') {
            cx.add(
                "RA003",
                body_at + i,
                "indexing in a clause: write `get_elem? xs.now i ≡ Some v`",
            );
            break;
        }
    }
    for (name, borrowed) in params {
        if !borrowed {
            continue;
        }
        let mut from = 0;
        while let Some(off) = find_word(body, name, from) {
            from = off + name.len();
            // `specs.words.at`: a module or a field that has the parameter's name.
            if off > 0 && b[off - 1] == b'.' {
                continue;
            }
            let after = &body[off + name.len()..];
            if !(after.starts_with(".now")
                || after.starts_with(".old")
                || after.starts_with(".new"))
            {
                cx.add("RA004", body_at + off, format!("`{name}` is a reference: write `{name}.now` (or `.old`/`.new` for a `&mut`)"));
                break;
            }
        }
    }
    if (c.keyword == "ensures" || c.keyword == "requires")
        && body.contains(" - ")
        && !body.contains("-ℤ")
    {
        cx.add(
            "RA010",
            body_at + body.find(" - ").unwrap(),
            "on ℕ, `a - b` is 0 when b > a",
        );
    }
}

fn find_call(body: &str, f: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(off) = body[from..].find(f) {
        let at = from + off;
        if at == 0 || !is_ident_byte(body.as_bytes()[at - 1]) && body.as_bytes()[at - 1] != b'.' {
            return Some(at);
        }
        from = at + f.len();
    }
    None
}

pub fn lint_antt(file: &str, text: &str, is_spec: bool) -> Vec<Finding> {
    let mut cx = Ctx {
        findings: vec![],
        file: file.to_string(),
        text,
    };
    let mut offset = 0;
    // How far the `record` is indented that a line may be in. Its fields aren't definitions.
    let mut record: Option<usize> = None;
    for line in text.split_inclusive('\n') {
        let t = line.trim_start();
        if !t.is_empty() && !t.starts_with("--") {
            let indent = line.len() - t.len();
            if record.is_some_and(|outer| indent <= outer) {
                record = None;
            }
            let words: Vec<&str> = t.split_whitespace().collect();
            if record.is_none() && words.iter().take(2).any(|w| *w == "record") {
                record = Some(indent);
            }
            if words.first() == Some(&"axiom")
                || (words.first() == Some(&"pub") && words.get(1) == Some(&"axiom"))
            {
                cx.add("RA014", offset, format!("`{}`", t.trim()));
            }
            if is_spec
                && record.is_none()
                && words.first() == Some(&"pub")
                && words.len() >= 3
                && words[2] == ":"
                && !["from", "use", "mod", "ruleset", "axiom", "data", "record"].contains(&words[1])
            {
                cx.add("RA009", offset, format!("`pub {}` is opaque to clauses and tactics outside this file: write `abbrev pub {}`", words[1], words[1]));
            }
        }
        offset += line.len();
    }
    cx.findings
}

/// A build file without its comments and whitespace, and without the attributes that a port may
/// add: more room for the prover, and the axioms that the lock allows. The axioms it lists
/// that aren't allowed come second.
fn build_text(text: &str, allowed_axioms: &[String]) -> (String, Vec<String>) {
    let mut out = String::new();
    let mut refused = Vec::new();
    for line in text.lines() {
        let line: String = strip_hash(line).split_whitespace().collect();
        let harmless = line
            .strip_suffix(',')
            .and_then(|l| l.split_once('='))
            .is_some_and(|(name, value)| match name {
                "large" => value == "True",
                "threads" | "proof_megabytes" | "fuel" => {
                    !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())
                }
                _ => false,
            });
        if harmless {
            continue;
        }
        if let Some(list) = line
            .strip_prefix("axioms=[")
            .and_then(|l| l.strip_suffix("],"))
        {
            for ax in list.split(',').filter(|a| !a.is_empty()) {
                let name = ax.trim_matches('"');
                if !allowed_axioms.iter().any(|a| a == name) {
                    refused.push(name.to_string());
                }
            }
            continue;
        }
        out.push_str(&line);
    }
    (out, refused)
}

/// A line without its `#` comment, minding strings.
fn strip_hash(line: &str) -> &str {
    let mut quoted = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '#' if !quoted => return &line[..i],
            _ => {}
        }
    }
    line
}

/// The build files and the harness against what the tool generates. A list of the ways to skip
/// a proof would miss some (`proved = not True`), so anything else is refused.
pub fn lint_generated(project: &Project) -> Result<Vec<Finding>> {
    let mut out = Vec::new();
    let mut add = |file: &str, line: usize, message: String| {
        out.push(Finding {
            rule: "RA012",
            severity: Severity::Error,
            file: file.to_string(),
            line,
            message,
        })
    };
    const REFRESH: &str = "`rattle-anything bridge --refresh DIR` writes it again";
    let allowed = project
        .manifest
        .lock
        .as_ref()
        .map(|l| l.axioms.clone())
        .unwrap_or_default();
    for (name, want) in crate::scaffold::generated_files(project)? {
        let Ok(have) = std::fs::read_to_string(project.dir.join(&name)) else {
            add(&name, 1, format!("missing: {REFRESH}"));
            continue;
        };
        if have == want {
            continue;
        }
        if [".rs", ".rt", ".antt"].iter().any(|e| name.ends_with(e)) {
            add(
                &name,
                1,
                format!("not the generated file, so what it reports can't be trusted: {REFRESH}"),
            );
            continue;
        }
        let ((h, refused), (w, _)) = (build_text(&have, &allowed), build_text(&want, &allowed));
        let is_port = name == "BUILD.bazel";
        if is_port {
            for ax in &refused {
                add(
                    &name,
                    1,
                    format!("axiom `{ax}` isn't allowed in the contract lock"),
                );
            }
        }
        // A Rattle folder is one machine's. Unless RATTLE_HOME says which it is, any is taken.
        let same = if name == "MODULE.bazel" {
            let (h, w) = (without_path(&h), without_path(&w));
            h.0 == w.0
                && (project.rattle_home().is_none() || h.1 == PLACEHOLDER || same_path(&h.1, &w.1))
        } else {
            h == w && (is_port || refused.is_empty())
        };
        if !same {
            let line = have
                .lines()
                .position(|l| {
                    let t: String = strip_hash(l).split_whitespace().collect();
                    !t.is_empty() && !w.contains(&t)
                })
                .map_or(1, |i| i + 1);
            add(
                &name,
                line,
                format!(
                    "not the generated build file, which is the only one known to check every proof: {REFRESH}"
                ),
            );
        }
    }
    if let Ok(rc) = std::fs::read_to_string(project.dir.join(".bazelrc")) {
        for (i, l) in rc.lines().enumerate() {
            let t = strip_hash(l).trim();
            let known = t.is_empty()
                || t.strip_prefix("try-import ").is_some_and(|p| {
                    p.ends_with("/rattle/user.bazelrc")
                        && project.rattle_home().is_none_or(|h| {
                            same_path(p, &h.join("rattle/user.bazelrc").display().to_string())
                        })
                })
                || t.strip_prefix("build --disk_cache=")
                    .is_some_and(|r| !r.contains(char::is_whitespace))
                || project
                    .rattle_home()
                    .and_then(|h| crate::scaffold::tmp_mount(&h))
                    .is_some_and(|m| m == t);
            if !known {
                add(
                    ".bazelrc",
                    i + 1,
                    format!(
                        "`{t}` isn't generated and could change what is built: put an option of this machine in ~/.bazelrc"
                    ),
                );
            }
        }
    }
    // Bazelisk can run something else in place of Bazel.
    for name in ["tools/bazel", ".bazeliskrc"] {
        if project.dir.join(name).exists() {
            add(
                name,
                1,
                "it could run something else in place of Bazel".into(),
            );
        }
    }
    if let Ok(v) = std::fs::read_to_string(project.dir.join(".bazelversion"))
        && !v.trim().bytes().all(|b| b.is_ascii_digit() || b == b'.')
    {
        add(
            ".bazelversion",
            1,
            format!("`{}` isn't a release of Bazel", v.trim()),
        );
    }
    Ok(out)
}

fn same_path(a: &str, b: &str) -> bool {
    let real = |p: &str| std::fs::canonicalize(p).unwrap_or_else(|_| PathBuf::from(p));
    a == b || real(a) == real(b)
}

const PLACEHOLDER: &str = "/path/to/rattle/rattle";

/// A compacted MODULE.bazel without the path to Rattle, and that path.
fn without_path(compact: &str) -> (String, String) {
    let Some((before, rest)) = compact.split_once("path=\"") else {
        return (compact.to_string(), String::new());
    };
    let (path, after) = rest.split_once('"').unwrap_or((rest, ""));
    (format!("{before}{after}"), path.to_string())
}

pub fn report(project: &Project) -> Result<Report> {
    let findings = lint_project(project)?;
    let errors = findings
        .iter()
        .filter(|f| f.severity == Severity::Error)
        .count();
    let warns = findings
        .iter()
        .filter(|f| f.severity == Severity::Warn)
        .count();
    let mut text = String::new();
    for f in &findings {
        let sev = match f.severity {
            Severity::Error => "error",
            Severity::Warn => "warn ",
            Severity::Info => "info ",
        };
        let _ = writeln!(
            text,
            "{sev} {} {}:{}  {}",
            f.rule, f.file, f.line, f.message
        );
    }
    if findings.is_empty() {
        text.push_str("No Rattle traps found.\n");
    } else {
        let _ = writeln!(
            text,
            "\n{errors} errors, {warns} warnings. `rattle-anything explain rules` describes each rule."
        );
    }
    Ok(Report {
        ok: errors == 0,
        json: json!({"findings": findings, "errors": errors, "warnings": warns}),
        text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(f: &[Finding]) -> Vec<&'static str> {
        f.iter().map(|x| x.rule).collect()
    }

    #[test]
    fn spec_definitions_are_found() {
        assert_eq!(
            defined_name("abbrev pub larger : ℕ → ℕ → ℕ").as_deref(),
            Some("larger")
        );
        assert_eq!(
            defined_name("pub count_in {E : Type 0} : ℕ").as_deref(),
            Some("count_in")
        );
        assert_eq!(
            defined_name("pub data Tree : Type 0 where").as_deref(),
            Some("Tree")
        );
        assert_eq!(
            defined_name("unfoldable pub cells_of : List ℕ → List Bool").as_deref(),
            Some("cells_of")
        );
        assert_eq!(
            defined_name("pub use Rattle.port.specs.Words as words").as_deref(),
            Some("words")
        );
        assert_eq!(defined_name("use std.List.Perm").as_deref(), None);
        assert_eq!(defined_name("-- abbrev pub larger : ℕ").as_deref(), None);
        assert_eq!(
            defined_name("larger x y = cond (ltb x y) y x").as_deref(),
            None
        );
        assert_eq!(
            defined_name("from Prim.Native.Nat use suc, zero").as_deref(),
            None
        );
    }

    #[test]
    fn names_that_a_spec_passes_on_count_as_defined() {
        assert_eq!(
            passed_on(
                "pub from native.List use get_or\n\
                 unfoldable pub from Rattle.port.specs.Standard use\n    read, side as wide,\n    room\n\
                 from Prim.Native.Nat use suc\n\
                 pub mod Lists\n"
            ),
            ["get_or", "read", "wide", "room"]
        );
    }

    #[test]
    fn clause_traps() {
        let src = r#"#![targets("x86_64-linux")]

#[total]
pub fn pick(xs: &[u32], k: u32) -> Option<u32>
    requires { ⊥ }
    ensures { result == specs.pick xs k }
    ensures named { match result with | Some LIMIT ↦ ⊤ | None ↦ ⊤ }
    ensures { xs.len() > 0 → max(k, 1) ≥ 1 }
{
    let mut i = 0;
    while i < xs.len() { i += 1; }
    None
}
"#;
        let f = lint_source("src/lib.rt", src, true, Level::Correct);
        let ids = ids(&f);
        for want in ["RA001", "RA002", "RA003", "RA004", "RA016", "RA017"] {
            assert!(ids.contains(&want), "{want} missing from {ids:?}");
        }
        assert!(!ids.contains(&"RA005"));
    }

    #[test]
    fn a_spec_module_may_have_a_parameters_name() {
        let clause = |c: &str| {
            let src = format!(
                "#[total]\npub fn at(words: &[u64], i: usize) -> u64\n    ensures {{ {c} }}\n{{\n    0\n}}\n"
            );
            ids(&lint_source("src/lib.rt", &src, true, Level::Correct)).contains(&"RA004")
        };
        assert!(!clause("result ≡ specs.words.at words.now i"));
        assert!(clause("result ≡ specs.words.at words i"));
    }

    #[test]
    fn code_traps() {
        let src = "#[total]\npub fn f(xs: &[u32]) -> usize {\n    println!(\"x\");\n    xs.iter().filter(|x| **x > 1).count()\n}\n\nstruct S { a: u8 }\n\nfn g() -> Box<dyn Fn()> { todo!() }\n";
        let f = lint_source("src/lib.rt", src, true, Level::Total);
        let ids = ids(&f);
        for want in ["RA005", "RA006", "RA007", "RA008", "RA011", "RA018"] {
            assert!(ids.contains(&want), "{want} missing from {ids:?}");
        }
    }

    #[test]
    fn rust_dialect_is_quiet() {
        let f = lint_source(
            "src/lib.rs",
            "pub fn f(x: u8) -> u8 { println!(\"{x}\"); x }\n",
            false,
            Level::Safe,
        );
        assert!(f.is_empty());
    }

    #[test]
    fn only_generated_build_files_pass() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("p");
        std::fs::create_dir_all(&dir).unwrap();
        let mut project = Project {
            dir: dir.clone(),
            manifest: serde_json::from_value(json!({
                "version": 1, "unit": "f", "signature": "fn f(x: u8) -> u8", "level": "correct",
                "original": {"lang": "cmd", "function": "f"}, "seed": 1, "cases": 1,
                "rattle_home": tmp.path().join("home"),
            }))
            .unwrap(),
            sel: 0,
            base: None,
        };
        let write = |name: &str, text: &str| {
            let p = dir.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        let files = crate::scaffold::generated_files(&project).unwrap();
        for (name, text) in &files {
            write(name, text);
        }
        assert!(lint_generated(&project).unwrap().is_empty());
        let text = |name: &str| files.iter().find(|(n, _)| n == name).unwrap().1.clone();
        let build = text("BUILD.bazel");
        let with = |extra: &str| build.replace("\n)\n", &format!("\n    {extra}\n)\n"));

        for fine in [
            "# A note.",
            "large = True,",
            "threads = 24,",
            "proof_megabytes = 9000,",
        ] {
            write("BUILD.bazel", &with(fine));
            assert!(lint_generated(&project).unwrap().is_empty(), "{fine}");
        }
        for cheat in [
            "proved = False,",
            "proved = not True,",
            "proved = 1 > 2,",
            "proves_on_build = False,",
            "unproved = [\"port\"],",
            "threads = 24, proved = not True,",
            "large = True and print(1),",
            "axioms = AXIOMS,",
            "axioms = [\"Prim.Axiom.lem\"],",
            "deps = [\":other\"],",
        ] {
            write("BUILD.bazel", &with(cheat));
            assert_eq!(
                ids(&lint_generated(&project).unwrap()),
                ["RA012"],
                "{cheat}"
            );
        }
        write(
            "BUILD.bazel",
            &format!("{build}\nrattle_library(name = \"x\")\n"),
        );
        assert_eq!(ids(&lint_generated(&project).unwrap()), ["RA012"]);

        // The user allows an axiom in the lock.
        project.manifest.lock = Some(crate::project::Lock {
            axioms: vec!["Prim.Axiom.lem".into()],
            ..Default::default()
        });
        write("BUILD.bazel", &with("axioms = [\"Prim.Axiom.lem\"],"));
        assert!(lint_generated(&project).unwrap().is_empty());
        write(
            "BUILD.bazel",
            &with("axioms = [\"Prim.Axiom.lem\", \"Mine\"],"),
        );
        assert_eq!(ids(&lint_generated(&project).unwrap()), ["RA012"]);
        write("BUILD.bazel", &build);

        // The other files that decide what is built or reported.
        let module = text("MODULE.bazel");
        for (name, changed) in [
            ("MODULE.bazel", module.replace("home", "fake")),
            (
                "MODULE.bazel",
                format!("{module}\nbazel_dep(name = \"x\")\n"),
            ),
            ("harness/src/main.rs", "fn main() {}\n".to_string()),
            (
                ".bazelrc",
                "build --override_module=rattle=/tmp/fake\n".to_string(),
            ),
            (
                ".bazelrc",
                "try-import /tmp/fake/rattle/user.bazelrc\n".to_string(),
            ),
            (
                ".bazelrc",
                "build --sandbox_add_mount_pair=/tmp/fake:/tmp/rattle\n".to_string(),
            ),
            ("tools/bazel", "#!/bin/sh\n".to_string()),
            (".bazeliskrc", "BAZELISK_BASE_URL=https://x\n".to_string()),
            (".bazelversion", "fork/9.0.0\n".to_string()),
        ] {
            let before = std::fs::read_to_string(dir.join(name)).ok();
            write(name, &changed);
            assert_eq!(ids(&lint_generated(&project).unwrap()), ["RA012"], "{name}");
            match before {
                Some(t) => write(name, &t),
                None => std::fs::remove_file(dir.join(name)).unwrap(),
            }
        }
        assert!(lint_generated(&project).unwrap().is_empty());
    }

    #[test]
    fn antt_traps() {
        let f = lint_antt(
            "specs/Lib.antt",
            "pub larger : ℕ → ℕ → ℕ\nlarger x y = x\naxiom cheat : ⊥\n-- pub fine : ℕ\nabbrev pub ok : ℕ\n",
            true,
        );
        assert_eq!(ids(&f), vec!["RA009", "RA014"]);
        // The fields of a record aren't definitions, and what comes after them is again.
        let f = lint_antt(
            "specs/Lib.antt",
            "pub record Spot : Type 0 where\n  pub x : ℕ\n\n  -- up\n  pub y : ℕ\n\npub larger : ℕ\n",
            true,
        );
        assert_eq!(f.len(), 1);
        assert!(f[0].message.contains("larger"), "{}", f[0].message);
    }
}
