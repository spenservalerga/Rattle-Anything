//! A light scanner for Rust and Rattle source: enough to find a function, its contract
//! clauses and its body without a full parser. Strings, chars and comments are masked first so
//! braces inside them don't count.

/// `src` with the contents of strings, char literals and comments replaced by spaces. Byte
/// offsets are unchanged, and newlines are kept.
pub fn mask(src: &str) -> String {
    blanked(src, true)
}

/// `src` with its comments replaced by spaces, and if `quoted`, what is inside quotes too.
fn blanked(src: &str, quoted: bool) -> String {
    let b = src.as_bytes();
    let mut out = b.to_vec();
    let mut i = 0;
    let blank = |out: &mut Vec<u8>, from: usize, to: usize| {
        for x in out.iter_mut().take(to).skip(from) {
            if *x != b'\n' {
                *x = b' ';
            }
        }
    };
    while i < b.len() {
        let c = b[i];
        if c == b'/' && i + 1 < b.len() && b[i + 1] == b'/' {
            let end = src[i..].find('\n').map(|e| i + e).unwrap_or(b.len());
            blank(&mut out, i, end);
            i = end;
        } else if c == b'/' && i + 1 < b.len() && b[i + 1] == b'*' {
            let mut depth = 1;
            let mut j = i + 2;
            while j < b.len() && depth > 0 {
                if b[j] == b'/' && j + 1 < b.len() && b[j + 1] == b'*' {
                    depth += 1;
                    j += 2;
                } else if b[j] == b'*' && j + 1 < b.len() && b[j + 1] == b'/' {
                    depth -= 1;
                    j += 2;
                } else {
                    j += 1;
                }
            }
            blank(&mut out, i, j);
            i = j;
        } else if c == b'r'
            && i + 1 < b.len()
            && (b[i + 1] == b'"' || b[i + 1] == b'#')
            && !prev_ident(b, i)
        {
            // Raw string r"..." or r#"..."#
            let mut j = i + 1;
            let mut hashes = 0;
            while j < b.len() && b[j] == b'#' {
                hashes += 1;
                j += 1;
            }
            if j < b.len() && b[j] == b'"' {
                let closing: Vec<u8> = std::iter::once(b'"')
                    .chain(std::iter::repeat_n(b'#', hashes))
                    .collect();
                let mut k = j + 1;
                while k < b.len() && !b[k..].starts_with(&closing) {
                    k += 1;
                }
                let end = (k + closing.len()).min(b.len());
                if quoted {
                    blank(&mut out, j + 1, k);
                }
                i = end;
            } else {
                i += 1;
            }
        } else if c == b'"' {
            let mut j = i + 1;
            while j < b.len() && b[j] != b'"' {
                if b[j] == b'\\' {
                    j += 1;
                }
                j += 1;
            }
            if quoted {
                blank(&mut out, i + 1, j.min(b.len()));
            }
            i = j + 1;
        } else if c == b'\'' {
            // A char literal, or a lifetime / label.
            if let Some(end) = char_literal_end(b, i) {
                if quoted {
                    blank(&mut out, i + 1, end);
                }
                i = end + 1;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| src.to_string())
}

fn prev_ident(b: &[u8], i: usize) -> bool {
    i > 0 && (b[i - 1] == b'_' || b[i - 1].is_ascii_alphanumeric())
}

fn char_literal_end(b: &[u8], i: usize) -> Option<usize> {
    let j = i + 1;
    if j >= b.len() {
        return None;
    }
    if b[j] == b'\\' {
        let mut k = j + 1;
        while k < b.len() && k < j + 12 {
            if b[k] == b'\'' {
                return Some(k);
            }
            k += 1;
        }
        return None;
    }
    // One UTF-8 char, then a quote.
    let len = utf8_len(b[j]);
    if j + len < b.len() && b[j + len] == b'\'' {
        return Some(j + len);
    }
    None
}

fn utf8_len(first: u8) -> usize {
    match first {
        0x00..=0x7f => 1,
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        _ => 4,
    }
}

pub fn is_ident_byte(b: u8) -> bool {
    b == b'_' || b.is_ascii_alphanumeric()
}

/// Finds `word` as a whole word in `code`, from `from`.
pub fn find_word(code: &str, word: &str, from: usize) -> Option<usize> {
    let b = code.as_bytes();
    let mut start = from;
    while let Some(off) = code.get(start..)?.find(word) {
        let i = start + off;
        let before_ok = i == 0 || !is_ident_byte(b[i - 1]);
        let after = i + word.len();
        let after_ok = after >= b.len() || !is_ident_byte(b[after]);
        if before_ok && after_ok {
            return Some(i);
        }
        start = i + word.len();
    }
    None
}

/// The index of the bracket that closes the one at `open`.
pub fn matching(code: &str, open: usize) -> Option<usize> {
    let b = code.as_bytes();
    let (o, c) = match b.get(open)? {
        b'(' => (b'(', b')'),
        b'[' => (b'[', b']'),
        b'{' => (b'{', b'}'),
        _ => return None,
    };
    let mut depth = 0i32;
    for (i, &x) in b.iter().enumerate().skip(open) {
        if x == o {
            depth += 1;
        } else if x == c {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

#[derive(Clone, Debug)]
pub struct Clause {
    /// `requires`, `ensures`, `spec`, ..., without the `*` of `requires*`.
    pub keyword: String,
    pub name: Option<String>,
    /// From the keyword through the closing brace.
    pub start: usize,
    pub end: usize,
    /// The proposition, without its braces.
    pub body: String,
}

#[derive(Clone, Debug)]
pub struct FnItem {
    /// The first attribute line above the function, or the line of `fn`.
    pub item_start: usize,
    pub fn_start: usize,
    /// Just after the return type (before any clause).
    pub header_end: usize,
    pub clauses: Vec<Clause>,
    pub body_open: usize,
    pub body_close: usize,
    pub attributes: Vec<String>,
}

impl FnItem {
    pub fn has_attr(&self, name: &str) -> bool {
        self.attributes.iter().any(|a| {
            let inner = a.trim_start_matches("#[").trim_end_matches(']').trim();
            inner == name || inner.starts_with(&format!("{name}("))
        })
    }
}

/// The words that start a clause of a header, as Rattle's own parser lists them.
const CLAUSE_KEYWORDS: [&str; 9] = [
    "requires",
    "ensures",
    "always",
    "canceled",
    "for",
    "ghost",
    "panics_only_if",
    "spec",
    "total_if",
];

/// Whether the word at `at..end` starts a clause. Only `requires` and `ensures` are keywords
/// everywhere; the others are names too, so what follows them decides, as it does for Rattle.
fn starts_clause(code: &str, at: usize, end: usize) -> bool {
    let word = &code[at..end];
    if !CLAUSE_KEYWORDS.contains(&word) {
        return false;
    }
    if word == "requires" || word == "ensures" {
        return true;
    }
    let b = code.as_bytes();
    let mut i = end;
    skip_ws(b, &mut i);
    match b.get(i) {
        Some(b'"') => word == "for",
        Some(b'{') | Some(b'*') => word != "for",
        Some(c) => word != "for" && is_ident_byte(*c),
        None => false,
    }
}

pub fn find_fn(src: &str, name: &str) -> Option<FnItem> {
    let code = mask(src);
    let b = code.as_bytes();
    let mut from = 0;
    loop {
        let at = find_word(&code, "fn", from)?;
        from = at + 2;
        let rest = &code[at + 2..];
        let trimmed = rest.trim_start();
        let name_at = at + 2 + (rest.len() - trimmed.len());
        if !trimmed.starts_with(name) {
            continue;
        }
        let after_name = name_at + name.len();
        if after_name < b.len() && is_ident_byte(b[after_name]) {
            continue;
        }
        // Past the type parameters, whose bounds may have parentheses: `<F: Fn(u8) -> u8>`.
        let params_from = if b.get(after_name) == Some(&b'<') {
            crate::generics::angle_end(&code, after_name)?
        } else {
            after_name
        };
        let open = code[params_from..].find('(')? + params_from;
        let close = matching(&code, open)?;
        let mut i = close + 1;
        skip_ws(b, &mut i);
        // Return type: up to `{`, `where` or a clause keyword at depth 0.
        let mut header_end = i;
        if code[i..].starts_with("->") {
            i += 2;
            let mut depth = 0i32;
            while i < b.len() {
                let c = b[i];
                if depth == 0 && c == b'{' {
                    break;
                }
                if depth == 0 && is_ident_byte(c) && (i == 0 || !is_ident_byte(b[i - 1])) {
                    let word_end = ident_end(b, i);
                    let w = &code[i..word_end];
                    if w == "where" || starts_clause(&code, i, word_end) {
                        break;
                    }
                }
                match c {
                    b'<' | b'(' | b'[' => depth += 1,
                    b'>' if i > 0 && b[i - 1] != b'-' => depth -= 1,
                    b')' | b']' => depth -= 1,
                    _ => {}
                }
                i += 1;
            }
            header_end = trim_back(b, i);
        } else {
            header_end = trim_back(b, header_end);
        }
        let mut clauses = Vec::new();
        loop {
            skip_ws(b, &mut i);
            if i >= b.len() {
                return None;
            }
            if b[i] == b'{' {
                break;
            }
            let word_end = ident_end(b, i);
            let w = &code[i..word_end];
            if w == "where" {
                // Its bounds end at the body or at the next clause.
                i = word_end;
                while i < b.len() && b[i] != b'{' {
                    if is_ident_byte(b[i]) {
                        let e = ident_end(b, i);
                        if starts_clause(&code, i, e) {
                            break;
                        }
                        i = e;
                    } else {
                        i += 1;
                    }
                }
                // Bounds are part of the header: they say for which types it is.
                header_end = trim_back(b, i);
            } else if word_end > i {
                // A clause: a word, then perhaps `*`, a name or a string, then braces. A word
                // that isn't known is taken as one too, so that no clause is mistaken for the
                // body and hidden with those after it.
                let start = i;
                let mut j = word_end;
                skip_ws(b, &mut j);
                if j < b.len() && b[j] == b'*' {
                    j += 1;
                    skip_ws(b, &mut j);
                }
                let mut cname = None;
                if j < b.len() && b[j] == b'"' {
                    j = code[j + 1..].find('"')? + j + 2;
                    skip_ws(b, &mut j);
                } else if j < b.len() && b[j] != b'{' {
                    let e = ident_end(b, j);
                    cname = Some(code[j..e].to_string());
                    j = e;
                    skip_ws(b, &mut j);
                }
                if j >= b.len() || b[j] != b'{' {
                    return None;
                }
                let end = matching(&code, j)?;
                clauses.push(Clause {
                    keyword: w.to_string(),
                    name: cname,
                    start,
                    end: end + 1,
                    body: src[j + 1..end].trim().to_string(),
                });
                i = end + 1;
            } else if b[i] == b';' {
                return None; // a declaration without a body
            } else {
                i += 1;
            }
        }
        let body_open = i;
        let body_close = matching(&code, body_open)?;
        let (item_start, attributes) = attributes_above(src, &code, at);
        return Some(FnItem {
            item_start,
            fn_start: at,
            header_end,
            clauses,
            body_open,
            body_close,
            attributes,
        });
    }
}

fn skip_ws(b: &[u8], i: &mut usize) {
    while *i < b.len() && b[*i].is_ascii_whitespace() {
        *i += 1;
    }
}

fn ident_end(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && is_ident_byte(b[i]) {
        i += 1;
    }
    i
}

fn trim_back(b: &[u8], mut i: usize) -> usize {
    while i > 0 && b[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    i
}

fn attributes_above(src: &str, code: &str, fn_at: usize) -> (usize, Vec<String>) {
    let line_start = code[..fn_at].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let mut start = line_start;
    let mut attrs = Vec::new();
    // Attributes on the same line as `fn`, e.g. `#[total] pub fn`.
    for a in inline_attrs(&code[line_start..fn_at]) {
        attrs.push(a);
    }
    let mut cursor = line_start;
    while cursor > 0 {
        let prev_end = cursor - 1;
        let prev_start = code[..prev_end].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let masked = code[prev_start..prev_end].trim();
        let original = src[prev_start..prev_end].trim();
        if masked.starts_with("#[") {
            for a in inline_attrs(masked) {
                attrs.push(a);
            }
            start = prev_start;
        } else if original.starts_with("///") || (masked.is_empty() && original.starts_with("//")) {
            start = prev_start;
        } else {
            break;
        }
        cursor = prev_start;
    }
    (start, attrs)
}

fn inline_attrs(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(off) = s[i..].find("#[") {
        let at = i + off;
        if let Some(end) = matching(s, at + 1) {
            out.push(s[at..=end].to_string());
            i = end + 1;
        } else {
            break;
        }
    }
    out
}

/// The unit's function in a port: the only `fn name` outside every brace, which is the one that
/// `port::name` calls. A second one, or one hidden in a module, would let a reader and a check
/// look at different functions.
pub fn find_unit(src: &str, name: &str) -> anyhow::Result<FnItem> {
    let code = mask(src);
    let mut found = Vec::new();
    for (start, end) in top_items(&code) {
        let mut from = start;
        // The first `fn` of the item, if it comes before any brace, is the item's own.
        let open = code[start..end].find('{').map_or(end, |o| start + o);
        while let Some(at) = find_word(&code[..open], "fn", from) {
            from = at + 2;
            let rest = code[from..open].trim_start();
            if rest.starts_with(name)
                && !rest[name.len()..].starts_with(|c: char| c == '_' || c.is_alphanumeric())
            {
                found.push((start, end));
            }
        }
    }
    match found.as_slice() {
        [] => anyhow::bail!("no `fn {name}` at the top level"),
        [(start, end)] => {
            let mut f = find_fn(&src[..*end], name)
                .filter(|f| f.fn_start >= *start)
                .or_else(|| {
                    // An earlier item holds a method of the same name: look past it.
                    let blank = " ".repeat(*start);
                    find_fn(&(blank + &src[*start..*end]), name)
                })
                .ok_or_else(|| anyhow::anyhow!("can't read the header of `fn {name}`"))?;
            if f.body_close + 1 != *end {
                anyhow::bail!("can't tell the clauses of `fn {name}` from its body");
            }
            f.item_start = f.item_start.max(*start);
            Ok(f)
        }
        _ => anyhow::bail!(
            "`fn {name}` is defined {} times at the top level",
            found.len()
        ),
    }
}

/// The top-level items of masked `code`: each runs from its first attribute or word through its
/// `;` or closing brace. A function's braces are its clauses' and then its body's, so it ends
/// at the last one of the run.
pub fn top_items(code: &str) -> Vec<(usize, usize)> {
    let b = code.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    loop {
        skip_ws(b, &mut i);
        if i >= b.len() {
            return out;
        }
        let start = i;
        let mut is_fn = false;
        // The item's own keyword is the first one. These run to a `;`, whatever braces they hold.
        let mut keyword_seen = false;
        let mut to_semicolon = false;
        // Whether a header word has come since the last closing brace of a function.
        let mut pending = true;
        while i < b.len() {
            match b[i] {
                b';' => {
                    i += 1;
                    break;
                }
                b'#' if b.get(i + 1) == Some(&b'!') => {
                    // An inner attribute is an item of its own.
                    let Some(e) = matching(code, i + 2) else {
                        i = b.len();
                        break;
                    };
                    i = e + 1;
                    break;
                }
                b'(' | b'[' => {
                    i = matching(code, i).map_or(b.len(), |e| e + 1);
                }
                b'{' => {
                    let was_clause = is_fn && pending;
                    i = matching(code, i).map_or(b.len(), |e| e + 1);
                    if to_semicolon && !is_fn {
                        continue;
                    }
                    if !was_clause {
                        break;
                    }
                    pending = false;
                }
                b'"' => {
                    i += 1;
                    while i < b.len() && b[i] != b'"' {
                        i += 1;
                    }
                    i += 1;
                }
                c if is_ident_byte(c) => {
                    let e = ident_end(b, i);
                    match &code[i..e] {
                        // `const fn` is a function, but `const F: fn(u8) = ..` isn't.
                        "fn" if !to_semicolon
                            || code[start..i].trim_end().ends_with("const")
                            || code[start..i].trim_end().ends_with("const unsafe") =>
                        {
                            is_fn = true;
                            keyword_seen = true;
                            pending = false;
                        }
                        "const" | "static" | "type" | "use" if !keyword_seen => {
                            keyword_seen = true;
                            to_semicolon = true;
                        }
                        "struct" | "enum" | "impl" | "trait" | "mod" | "union" => {
                            keyword_seen = true
                        }
                        _ if is_fn && starts_clause(code, i, e) => pending = true,
                        _ => {}
                    }
                    i = e;
                }
                _ => i += 1,
            }
        }
        out.push((start, i));
    }
}

/// `src` without its comments, with whitespace collapsed.
fn without_comments(src: &str) -> String {
    collapse(&blanked(src, false))
}

/// The words of a text, for asking whether it may name something.
pub fn words(text: &str) -> std::collections::HashSet<String> {
    text.split(|c: char| c != '_' && !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

/// The items outside functions that the contract may depend on, comments left out: each type,
/// constant and import whose name `known` has, or that another such item names, and each item
/// whose names can't be told, such as a macro's call. `known` grows with what they name. Other
/// functions are left out, since their own proofs cover them, but not `const fn`, which a
/// constant's value may come from.
pub fn contract_items(src: &str, known: &mut std::collections::HashSet<String>) -> Vec<String> {
    let items = split_items(src);
    let mut taken = vec![false; items.len()];
    loop {
        let before = taken.iter().filter(|t| **t).count();
        for (i, (text, names)) in items.iter().enumerate() {
            let named = match names {
                None => true,
                Some(ns) => ns.iter().any(|n| known.contains(n)),
            };
            if !taken[i] && named {
                taken[i] = true;
                known.extend(words(text));
            }
        }
        if taken.iter().filter(|t| **t).count() == before {
            break;
        }
    }
    items
        .into_iter()
        .zip(taken)
        .filter(|(_, t)| *t)
        .map(|((text, _), _)| text)
        .collect()
}

/// The names that a `use` without a glob brings: the last word of each path, or its alias.
fn imported(item: &str) -> Vec<String> {
    let body = item.trim_start_matches("use ").trim_end_matches(';');
    let mut out = Vec::new();
    for part in body.split([',', '{', '}']) {
        let part = part.trim();
        if part.is_empty() || part.ends_with("::") {
            continue;
        }
        if let Some(last) = part.rsplit([':', ' ']).next() {
            if last != "self" {
                out.push(last.to_string());
            }
        }
    }
    // `a::{self}` brings `a`.
    if body.contains("self") {
        out.extend(words(body));
    }
    out
}

/// Every item but plain functions, as its text and the names that it can be known by. None
/// means that it can't be told, so it always counts.
fn split_items(src: &str) -> Vec<(String, Option<Vec<String>>)> {
    let code = mask(src);
    let mut out = Vec::new();
    for (start, end) in top_items(&code) {
        let masked = collapse(&code[start..end]);
        if masked == ";" || masked.starts_with("#![") {
            continue;
        }
        let text = without_comments(&src[start..end]);
        // Past attributes and visibility, to the item's own words.
        let mut rest = masked.as_str();
        loop {
            rest = rest.trim_start();
            if rest.starts_with("#[") {
                match matching(rest, 1) {
                    Some(e) => rest = &rest[e + 1..],
                    None => break,
                }
            } else if let Some(r) = rest.strip_prefix("pub(") {
                rest = r.split_once(')').map_or("", |x| x.1);
            } else if let Some(r) = rest.strip_prefix("pub ") {
                rest = r;
            } else {
                break;
            }
        }
        let head = rest.split(['{', '=', ';']).next().unwrap_or(rest);
        let head_words: Vec<&str> = head
            .split(|c: char| c != '_' && !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        let first = head_words.first().copied().unwrap_or("");
        let is_fn = head_words.contains(&"fn")
            && matches!(first, "fn" | "const" | "unsafe" | "async" | "extern");
        let names = match first {
            _ if is_fn && first != "const" => continue,
            _ if is_fn => head_words
                .iter()
                .skip_while(|w| **w != "fn")
                .nth(1)
                .map(|w| vec![w.to_string()]),
            "struct" | "enum" | "union" | "const" | "static" | "type" | "trait" => head_words
                .iter()
                .skip(1)
                .find(|w| **w != "mut")
                .map(|w| vec![w.to_string()]),
            // An impl can change what a type of the contract means, as `Model` does.
            "impl" => Some(head_words.iter().skip(1).map(|w| w.to_string()).collect()),
            // `use a::b as c` brings `c`, but a glob can bring anything.
            "use" if !rest.contains('*') => Some(imported(rest)),
            // A module in this file: its items may be named through it.
            "mod" if rest.contains('{') => {
                let (o, c) = (start + code[start..end].find('{').unwrap_or(0), end - 1);
                out.extend(split_items(&src[o + 1..c]));
                continue;
            }
            // `mod file;`, whose file is read on its own.
            "mod" => continue,
            _ => None,
        };
        out.push((text, names));
    }
    out
}

/// `fn name(..) -> T`, with whitespace collapsed, for signature inference.
pub fn rust_fn_header(src: &str, name: &str) -> Option<String> {
    let f = find_fn(src, name)?;
    Some(collapse(&src[f.fn_start..f.header_end]))
}

pub fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The comment lines right above `at` that start with `mark` (`//`, `///`, `--`), as one text. A blank line
/// parts paragraphs, and attributes may stand between a function and its comment.
pub fn words_above(src: &str, at: usize, mark: &str) -> Option<String> {
    let start = src[..at].rfind('\n').map_or(0, |i| i + 1);
    if mark == "//" && !src[start..at].trim().is_empty() {
        return None;
    }
    let mut lines = Vec::new();
    for line in src[..start].lines().rev() {
        let t = line.trim();
        let Some(words) = t.strip_prefix(mark) else {
            if lines.is_empty() && t.starts_with("#[") {
                continue;
            }
            break;
        };
        lines.push(words.trim());
    }
    lines.reverse();
    let text: Vec<String> = lines
        .split(|l| l.is_empty())
        .filter(|p| !p.is_empty())
        .map(|p| p.join(" "))
        .collect();
    (!text.is_empty()).then(|| text.join("\n\n"))
}

/// The contract of a function, as it would be reviewed: attributes, header and clauses.
pub fn contract_text(src: &str, f: &FnItem) -> String {
    let mut out = String::new();
    for a in &f.attributes {
        out.push_str(&collapse(a));
        out.push('\n');
    }
    out.push_str(&collapse(&src[f.fn_start..f.header_end]));
    out.push('\n');
    for c in &f.clauses {
        out.push_str("    ");
        out.push_str(&collapse(&src[c.start..c.end]));
        out.push('\n');
    }
    out
}

/// Inner attributes of a file, such as `#![total]`.
pub fn inner_attrs(src: &str) -> Vec<String> {
    let code = mask(src);
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(off) = code[i..].find("#![") {
        let at = i + off;
        if let Some(end) = matching(&code, at + 2) {
            out.push(collapse(&src[at..=end]));
            i = end + 1;
        } else {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r#"#![targets("x86_64-linux")]

/// The larger of two.
#[total]
pub fn max(x: u8, y: u8) -> u8
    requires { x < 200 }
    ensures big { result ≡ specs.larger x y }
{
    let s = "}{";
    if x < y { y } else { x }
}

fn other() {}
"#;

    #[test]
    fn a_header_has_its_bounds() {
        let src = "fn f<F: Fn(u8) -> u8, T>(f: F, x: T) -> T\nwhere\n    T: Ord,\n    ensures { result ≡ x }\n{ x }";
        assert_eq!(
            rust_fn_header(src, "f").unwrap(),
            "fn f<F: Fn(u8) -> u8, T>(f: F, x: T) -> T where T: Ord,"
        );
        assert_eq!(find_fn(src, "f").unwrap().clauses.len(), 1);
    }

    #[test]
    fn finds_clauses_and_body() {
        let f = find_fn(SRC, "max").unwrap();
        assert_eq!(f.clauses.len(), 2);
        assert_eq!(f.clauses[0].keyword, "requires");
        assert_eq!(f.clauses[1].name.as_deref(), Some("big"));
        assert_eq!(f.clauses[1].body, "result ≡ specs.larger x y");
        assert!(SRC[f.body_open..=f.body_close].contains("\"}{\""));
        assert!(SRC[f.body_open..=f.body_close].trim_end().ends_with('}'));
        assert!(f.has_attr("total"));
        assert!(SRC[f.item_start..].starts_with("/// The larger"));
        assert_eq!(
            rust_fn_header(SRC, "max").unwrap(),
            "fn max(x: u8, y: u8) -> u8"
        );
        assert_eq!(inner_attrs(SRC), vec!["#![targets(\"x86_64-linux\")]"]);
    }

    #[test]
    fn no_clause_hides_the_ones_after_it() {
        for hidden in [
            "spec { x }",
            "canceled { x }",
            "requires* { x }",
            "ensures io { x }",
            "for \"a\" { x }",
            "unknown { x }",
        ] {
            let src = format!(
                "#[total]\npub fn f(x: u8) -> u8\nwhere u8: Copy\n    ensures {{ a }}\n    {hidden}\n    requires {{ ⊥ }}\n{{ x }}\n"
            );
            let f = find_fn(&src, "f").unwrap();
            assert_eq!(f.clauses.len(), 3, "{hidden}");
            assert_eq!(f.clauses[2].body, "⊥", "{hidden}");
            assert_eq!(&src[f.body_open..=f.body_close], "{ x }", "{hidden}");
            assert!(contract_text(&src, &f).contains(hidden));
        }
        // These words are names too, wherever no clause can be meant.
        let f = find_fn("fn g(a: spec::T) -> always::U { spec }", "g").unwrap();
        assert!(f.clauses.is_empty());
    }

    #[test]
    fn a_unit_is_the_one_top_level_function() {
        let two = "impl S { fn f(&self) -> u8 { 1 } }\n#[total]\nfn f(x: u8) -> u8\n    requires { a }\n{ x }\nfn h() {}\n";
        let f = find_unit(two, "f").unwrap();
        assert_eq!(f.clauses.len(), 1);
        assert!(f.has_attr("total"));
        assert_eq!(&two[f.body_open..=f.body_close], "{ x }");
        assert!(find_unit("mod m { fn f() {} }", "f").is_err());
        let twice = "#[cfg(a)]\nfn f() {}\nfn f() {}\n";
        assert!(
            find_unit(twice, "f")
                .unwrap_err()
                .to_string()
                .contains("2 times")
        );
        assert!(find_unit("fn f() what { a } { b }", "f").is_err());
    }

    #[test]
    fn a_contract_depends_on_items_it_names() {
        let src = "//! Doc.\n#![total]\nuse a::b;\nuse c::Pair;\n/// A note.\npub const LIMIT: u8 = half(BASE); // why\nconst BASE: u8 = 20;\nconst OTHER: u8 = 3;\nconst fn half(x: u8) -> u8 { x / 2 }\nfn helper() -> u8 { 1 }\n#[derive(Drop)]\npub struct P { a: Inner }\nenum Inner { A(&'static str) }\nstruct Unused;\nimpl Model for P { type M = u8; }\nimpl Unused { fn z() {} }\nmake!(P);\nuse d::{e::Inner2, f as LIMIT2};\nconst Q: P = P { a: Inner::A(\"// {\") };\n";
        let mut known = words("fn f(p: P) ensures { result ≡ types.LIMIT }");
        let items = contract_items(src, &mut known);
        assert_eq!(
            items,
            [
                "pub const LIMIT: u8 = half(BASE);",
                "const BASE: u8 = 20;",
                "const fn half(x: u8) -> u8 { x / 2 }",
                "#[derive(Drop)] pub struct P { a: Inner }",
                "enum Inner { A(&'static str) }",
                "impl Model for P { type M = u8; }",
                "make!(P);",
            ]
        );
        let mut known = words("LIMIT2");
        assert!(
            contract_items(src, &mut known)
                .contains(&"use d::{e::Inner2, f as LIMIT2};".to_string())
        );
        let mut known = words("Q");
        assert!(
            contract_items(src, &mut known)
                .contains(&"const Q: P = P { a: Inner::A(\"// {\") };".to_string())
        );
    }

    #[test]
    fn generic_return_types() {
        let src = "fn f(a: &[u8]) -> Option<Vec<u8>> where u8: Copy { None }";
        let f = find_fn(src, "f").unwrap();
        assert_eq!(
            &src[f.fn_start..f.header_end],
            "fn f(a: &[u8]) -> Option<Vec<u8>> where u8: Copy"
        );
        assert_eq!(&src[f.body_open..=f.body_close], "{ None }");
    }

    #[test]
    fn masks_comments_and_chars() {
        let m = mask("let c = '{'; // }\nlet l: &'a str = \"{\";");
        assert!(!m.contains('{'));
        assert!(m.contains("&'a str"));
    }
}
