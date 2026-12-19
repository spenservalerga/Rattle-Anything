//! A light scanner for Rust and Rattle source: enough to find a function, its contract
//! clauses and its body without a full parser. Strings, chars and comments are masked first so
//! braces inside them don't count.

/// `src` with the contents of strings, char literals and comments replaced by spaces. Byte
/// offsets are unchanged, and newlines are kept.
pub fn mask(src: &str) -> String {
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
                blank(&mut out, j + 1, k);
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
            blank(&mut out, i + 1, j.min(b.len()));
            i = j + 1;
        } else if c == b'\'' {
            // A char literal, or a lifetime / label.
            if let Some(end) = char_literal_end(b, i) {
                blank(&mut out, i + 1, end);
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
    /// `requires`, `ensures`, `always` or `panics_only_if`
    pub keyword: String,
    #[allow(dead_code)]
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

pub const CLAUSE_KEYWORDS: [&str; 5] = [
    "requires",
    "ensures",
    "always",
    "panics_only_if",
    "total_if",
];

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
        let open = code[after_name..].find('(')? + after_name;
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
                    if w == "where" || CLAUSE_KEYWORDS.contains(&w) {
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
            if CLAUSE_KEYWORDS.contains(&w) {
                let start = i;
                let mut j = word_end;
                skip_ws(b, &mut j);
                let mut cname = None;
                if j < b.len() && b[j] != b'{' {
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
            } else if w == "where" {
                while i < b.len() && b[i] != b'{' {
                    i += 1;
                }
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

/// `fn name(..) -> T`, with whitespace collapsed, for signature inference.
pub fn rust_fn_header(src: &str, name: &str) -> Option<String> {
    let f = find_fn(src, name)?;
    Some(collapse(&src[f.fn_start..f.header_end]))
}

pub fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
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
    fn generic_return_types() {
        let src = "fn f(a: &[u8]) -> Option<Vec<u8>> where u8: Copy { None }";
        let f = find_fn(src, "f").unwrap();
        assert_eq!(
            &src[f.fn_start..f.header_end],
            "fn f(a: &[u8]) -> Option<Vec<u8>>"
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
