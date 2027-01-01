//! Preview: turn a Rattle port into plain Rust by removing what only proofs see (contracts,
//! ghost code, `prove!`, Rattle's marks), so rustc can run it in seconds while Rattle's own
//! build takes minutes and its toolchain hours to bootstrap.
//!
//! A preview says how the port behaves, and nothing about its proofs. Overflow checks are on,
//! so an overflow that a proof would have to rule out shows up as an abort.

use crate::source::{is_ident_byte, mask, matching};

/// Attributes that only Rattle reads.
const RATTLE_ATTRS: &[&str] = &[
    "total",
    "never_panics",
    "unconfined",
    "partial",
    "targets",
    "dialect",
    "derive_drop",
];

pub fn strip(src: &str, rattle_syntax: bool) -> String {
    let mut s = src.to_string();
    s = remove_attrs(&s);
    s = remove_drop_derives(&s);
    s = remove_bounds(&s);
    if rattle_syntax {
        s = remove_keyword_blocks(&s);
        s = remove_levels(&s);
        s = remove_model_impls(&s);
        s = s.replace("&pin mut ", "&mut ");
    }
    s
}

fn remove_attrs(src: &str) -> String {
    let code = mask(src);
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    let b = code.as_bytes();
    while i < b.len() {
        if b[i] == b'#' {
            let (inner, open) = if code[i..].starts_with("#![") {
                (true, i + 2)
            } else if code[i..].starts_with("#[") {
                (false, i + 1)
            } else {
                (false, usize::MAX)
            };
            if open != usize::MAX
                && let Some(close) = matching(&code, open)
            {
                let body = code[open + 1..close].trim();
                let name: String = body
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                if RATTLE_ATTRS.contains(&name.as_str()) {
                    let _ = inner;
                    i = close + 1;
                    // Drop the rest of the line if it is now empty.
                    let line_rest =
                        &code[i..code[i..].find('\n').map(|n| i + n).unwrap_or(code.len())];
                    if line_rest.trim().is_empty()
                        && out.trim_end_matches([' ', '\t']).ends_with('\n')
                    {
                        while out.ends_with(' ') || out.ends_with('\t') {
                            out.pop();
                        }
                        i += line_rest.len();
                        if i < b.len() && b[i] == b'\n' {
                            i += 1;
                        }
                    }
                    continue;
                }
            }
        }
        let ch = src[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn remove_drop_derives(src: &str) -> String {
    let code = mask(src);
    let mut out = String::new();
    let mut last = 0;
    let mut from = 0;
    while let Some(off) = code[from..].find("#[derive(") {
        let open = from + off + "#[derive".len();
        let Some(close) = matching(&code, open) else {
            break;
        };
        let items: Vec<&str> = code[open + 1..close]
            .split(',')
            .map(|x| x.trim())
            .filter(|x| !x.is_empty())
            .collect();
        let kept: Vec<&str> = items.iter().copied().filter(|x| *x != "Drop").collect();
        if kept.len() != items.len() {
            let attr_start = from + off;
            let attr_end = matching(&code, attr_start + 1).unwrap_or(close + 1) + 1;
            out.push_str(&src[last..attr_start]);
            if !kept.is_empty() {
                out.push_str(&format!("#[derive({})]", kept.join(", ")));
            } else {
                // Leave a blank so line numbers stay close.
            }
            last = attr_end;
        }
        from = close + 1;
    }
    out.push_str(&src[last..]);
    out
}

/// Bounds that only Rattle has: Rust drops any value, and `ExactClone` is about proofs.
const RATTLE_BOUNDS: &[&str] = &["Drop", "ExactClone", "Unconditional"];

/// Removes those bounds from headers: `T: Eq + Drop`, `T: Drop`, `Box<dyn S + Drop>`.
fn remove_bounds(src: &str) -> String {
    let mut s = src.to_string();
    for bound in RATTLE_BOUNDS {
        let mut from = 0;
        loop {
            let code = mask(&s);
            let Some(at) = crate::source::find_word(&code, bound, from) else {
                break;
            };
            let end = at + bound.len();
            let before = code[..at].trim_end();
            let after = &code[end..];
            let ends = after
                .trim_start()
                .starts_with(['+', ',', '>', '{', ')', ';'])
                && !after.trim_start().starts_with(">=");
            if before.ends_with('+') && ends {
                s.replace_range(before.trim_end_matches('+').trim_end().len()..end, "");
                from = 0;
            } else if before.ends_with(':') && !before.ends_with("::") && ends {
                // `T: Drop + Eq` keeps its colon.
                let (start, stop) = match after.trim_start().strip_prefix('+') {
                    Some(rest) => (at, code.len() - rest.trim_start().len()),
                    None => (before.len() - 1, end),
                };
                s.replace_range(start..stop, "");
                from = 0;
            } else {
                from = end;
            }
        }
    }
    s.lines()
        .filter(|l| {
            !matches!(
                l.trim(),
                "use std::clone::ExactClone;" | "use core::clone::ExactClone;"
            )
        })
        .map(|l| format!("{l}\n"))
        .collect()
}

/// Removes contract clauses, `ghost` items and statements, and `prove!` blocks.
fn remove_keyword_blocks(src: &str) -> String {
    let code = mask(src);
    let b = code.as_bytes();
    let mut cut: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if !is_ident_byte(b[i]) || (i > 0 && is_ident_byte(b[i - 1])) {
            i += 1;
            continue;
        }
        let mut e = i;
        while e < b.len() && is_ident_byte(b[e]) {
            e += 1;
        }
        let word = &code[i..e];
        let span = match word {
            "requires" | "ensures" | "always" | "canceled" | "panics_only_if" | "spec"
            | "total_if" => clause_span(&code, i, e),
            "ghost" => ghost_span(&code, i, e),
            "prove" if code[e..].starts_with('!') => macro_span(&code, i, e + 1),
            _ => None,
        };
        match span {
            Some(end) => {
                cut.push((i, end));
                i = end;
            }
            None => i = e,
        }
    }
    let mut out = String::new();
    let mut last = 0;
    for (s, e) in cut {
        out.push_str(&src[last..s]);
        last = e;
    }
    out.push_str(&src[last..]);
    out
}

/// Removes universe levels, which only contracts use: `fn f<level l>(..) where l >= 1, logic l`.
/// Clauses have to be gone already, so that a header ends at its first brace.
fn remove_levels(src: &str) -> String {
    let mut s = src.to_string();
    let mut from = 0;
    loop {
        let code = mask(&s);
        let Some(at) = crate::source::find_word(&code, "level", from) else {
            return s;
        };
        from = at + "level".len();
        let name_at = skip_ws(code.as_bytes(), from);
        let before = code[..at].trim_end();
        let Some(name_end) = ident_after(&code, name_at) else {
            continue;
        };
        let after = skip_ws(code.as_bytes(), name_end);
        let next = code.as_bytes().get(after).copied();
        if name_at == from || !before.ends_with(['<', ',']) || !matches!(next, Some(b',' | b'>')) {
            continue;
        }
        let level = code[name_at..name_end].to_string();
        // The bounds first, since they come after it.
        let header_end = code[after..]
            .find(['{', ';'])
            .map_or(s.len(), |n| after + n);
        if let Some(bounds) = crate::source::find_word(&code[..header_end], "where", after) {
            // Not from `s`, which may have comments here, above each clause that is gone.
            let kept: Vec<&str> = code[bounds + "where".len()..header_end]
                .split(',')
                .map(str::trim)
                .filter(|bound| !bound.is_empty() && !is_level_bound(bound, &level))
                .collect();
            let bounds_left = if kept.is_empty() {
                String::new()
            } else {
                format!("where {} ", kept.join(", "))
            };
            s.replace_range(bounds..header_end, &bounds_left);
        }
        // Then the parameter, with a comma, or with the brackets if there is no other.
        let (start, end) = match (before.ends_with('<'), next) {
            (true, Some(b'>')) => (before.len() - 1, after + 1),
            (true, _) => (at, skip_ws(code.as_bytes(), after + 1)),
            (false, _) => (before.len() - 1, after),
        };
        s.replace_range(start..end, "");
        from = start;
    }
}

/// The universe levels that a function's header names, and their bounds: `l`, with `l >= 1` and `logic l`.
pub fn levels(header: &str) -> (Vec<String>, Vec<String>) {
    let code = mask(header);
    let (params, rest) = match code.find(['<', '(']) {
        Some(at) if code.as_bytes()[at] == b'<' => {
            let end = crate::generics::angle_end(&code, at).unwrap_or(at);
            (&code[at + 1..end.max(at + 1)], &code[end..])
        }
        _ => ("", code.as_str()),
    };
    let names: Vec<String> = params
        .trim_end_matches('>')
        .split(',')
        .filter_map(|p| p.trim().strip_prefix("level "))
        .map(|name| name.trim().to_string())
        .collect();
    let bounds = match crate::source::find_word(rest, "where", 0) {
        Some(at) => rest[at + "where".len()..]
            .split(',')
            .map(str::trim)
            .filter(|bound| names.iter().any(|level| is_level_bound(bound, level)))
            .map(str::to_string)
            .collect(),
        None => Vec::new(),
    };
    (names, bounds)
}

/// `logic l` or `l >= 1`
fn is_level_bound(bound: &str, level: &str) -> bool {
    let words: Vec<&str> = bound.split_whitespace().collect();
    match words.as_slice() {
        ["logic", name] => *name == level,
        [name, ">=", least] => *name == level && least.bytes().all(|c| c.is_ascii_digit()),
        _ => false,
    }
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn ident_after(code: &str, i: usize) -> Option<usize> {
    let b = code.as_bytes();
    let mut j = i;
    while j < b.len() && is_ident_byte(b[j]) {
        j += 1;
    }
    (j > i).then_some(j)
}

/// `ensures name? { .. }`, or `ensures* { .. }`
fn clause_span(code: &str, _start: usize, kw_end: usize) -> Option<usize> {
    let b = code.as_bytes();
    let mut j = skip_ws(b, kw_end);
    if j < b.len() && b[j] == b'*' {
        j = skip_ws(b, j + 1);
    }
    if j < b.len() && b[j] != b'{' {
        j = skip_ws(b, ident_after(code, j)?);
    }
    if j >= b.len() || b[j] != b'{' {
        return None;
    }
    Some(matching(code, j)? + 1)
}

/// `ghost { .. };`, `ghost name: { .. },` and `ghost Name = { .. };`
fn ghost_span(code: &str, _start: usize, kw_end: usize) -> Option<usize> {
    let b = code.as_bytes();
    let mut j = skip_ws(b, kw_end);
    if j < b.len() && b[j] != b'{' {
        j = skip_ws(b, ident_after(code, j)?);
        if j < b.len() && (b[j] == b':' || b[j] == b'=') {
            j = skip_ws(b, j + 1);
        } else {
            return None;
        }
    }
    if j >= b.len() || b[j] != b'{' {
        return None;
    }
    let mut end = matching(code, j)? + 1;
    let k = skip_ws(b, end);
    if k < b.len() && (b[k] == b';' || b[k] == b',') {
        end = k + 1;
    }
    Some(end)
}

/// `prove! { .. };`
fn macro_span(code: &str, _start: usize, after_bang: usize) -> Option<usize> {
    let b = code.as_bytes();
    let j = skip_ws(b, after_bang);
    if j >= b.len() || !matches!(b[j], b'{' | b'(' | b'[') {
        return None;
    }
    let mut end = matching(code, j)? + 1;
    let k = skip_ws(b, end);
    if k < b.len() && b[k] == b';' {
        end = k + 1;
    }
    Some(end)
}

/// `impl Model for T { .. }` only gives contracts a view of `T`.
fn remove_model_impls(src: &str) -> String {
    let code = mask(src);
    let mut out = String::new();
    let mut last = 0;
    let mut from = 0;
    while let Some(off) = code[from..].find("impl Model for") {
        let start = from + off;
        let Some(open_rel) = code[start..].find('{') else {
            break;
        };
        let open = start + open_rel;
        let Some(close) = matching(&code, open) else {
            break;
        };
        out.push_str(&src[last..start]);
        last = close + 1;
        from = close + 1;
    }
    out.push_str(&src[last..]);
    out.lines()
        .filter(|l| {
            let t = l.trim();
            !(t == "use std::marker::Model;" || t == "use std::marker::Unconditional;")
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_bounds_that_only_rattle_has() {
        let s = strip(
            "use std::clone::ExactClone;\npub fn f<T: Clone + ExactClone + Drop, U: Drop, V: Drop + Ord>(x: Box<dyn S + Drop>) {}\nimpl Drop for A {}\n",
            true,
        );
        assert_eq!(
            s,
            "pub fn f<T: Clone, U, V: Ord>(x: Box<dyn S>) {}\nimpl Drop for A {}\n"
        );
    }

    #[test]
    fn strips_a_contract() {
        let src = r#"#![targets("x86_64-linux")]

ghost { from native.List use get_elem? as item_at };

#[total]
pub fn max(x: u8, y: u8) -> u8
    requires { x < 200 }
    ensures big { result ≡ specs.larger x y }
{
    let s = "ensures { }";
    prove! { x + y < 256 };
    if x < y { y } else { x }
}

#[derive(Drop, Debug)]
pub struct Even {
    n: u8,
    ghost even: { n % 2 ≡ 0 },
}

impl Model for Even {
    ghost Value = { ℕ };
    ghost Even = { λ n. n };
}
"#;
        let out = strip(src, true);
        assert!(!out.contains("requires"));
        assert!(!out.contains("ghost"));
        assert!(!out.contains("prove!"));
        assert!(!out.contains("#[total]"));
        assert!(!out.contains("targets"));
        assert!(!out.contains("Model"));
        assert!(out.contains("\"ensures { }\""), "strings are kept: {out}");
        assert!(out.contains("#[derive(Debug)]"));
        assert!(out.contains("pub fn max(x: u8, y: u8) -> u8"));
        assert!(out.contains("if x < y { y } else { x }"));
    }

    #[test]
    fn strips_levels() {
        let s = strip(
            "pub fn f<level l>(x: u8) -> bool\n    where l >= 1, logic l\n    // Far, and { so on.\n    ensures { result ≡ true → specs.Far x }\n{\n    let level = x; level > 1\n}\n",
            true,
        );
        assert_eq!(
            s.split_whitespace().collect::<Vec<_>>().join(" "),
            "pub fn f(x: u8) -> bool { let level = x; level > 1 }"
        );
        let s = strip(
            "fn g<level l, T, level m>(x: T) where T: Ord, logic l, logic m, m >= 2 {}\nfn h(level: u8, l: u8) {}\n",
            true,
        );
        assert_eq!(
            s,
            "fn g<T>(x: T) where T: Ord {}\nfn h(level: u8, l: u8) {}\n"
        );
    }

    #[test]
    fn finds_levels() {
        let (names, bounds) = levels(
            "fn g<level l, T: Ord, level m>(x: T) -> bool\n    where T: Ord, l >= 1, logic l",
        );
        assert_eq!(names, ["l", "m"]);
        assert_eq!(bounds, ["l >= 1", "logic l"]);
        assert_eq!(levels("fn g(x: Vec<u8>) -> bool"), (vec![], vec![]));
    }

    #[test]
    fn rust_dialect_keeps_names() {
        let src = "#![dialect(Rust)]\nfn f(ensures: u8) -> u8 { ensures }\n";
        let out = strip(src, false);
        assert_eq!(out.trim(), "fn f(ensures: u8) -> u8 { ensures }");
    }
}
