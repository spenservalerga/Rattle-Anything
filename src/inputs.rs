//! Inputs drawn from a signature's types: edges first, then seeded random values.
//!
//! Recording and held-out checks use different seeds, so a port that memorized the recording
//! still meets inputs it has never seen.

use crate::program::{self, Shape};
use crate::sig::{IntKind, Signature, Ty};
use crate::wire;
use serde_json::{Number, Value};
use std::collections::HashSet;

/// SplitMix64: small, fast and reproducible across platforms.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed ^ 0x9e37_79b9_7f4a_7c15)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.next() % n }
    }

    pub fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }

    /// Uniform in [lo, hi].
    pub fn range(&mut self, lo: i128, hi: i128) -> i128 {
        let span = (hi - lo) as u128 + 1;
        let r = ((self.next() as u128) << 64 | self.next() as u128) % span;
        lo + r as i128
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    /// NaN is a valid input only in the Rust dialect. Plain Rattle's `f64` operators owe a proof
    /// that no NaN appears, so ports at level 1 and up are not fed one.
    pub allow_nan: bool,
    /// The longest list or string drawn at random.
    pub max_len: usize,
    /// Integers the original's source names (see `source_ints`): with their neighbours, they
    /// join every integer's edges, so a boundary like `0xD800` is tried from both sides.
    pub consts: Vec<i128>,
    /// Texts the source names (see `source_words`), such as what a parser looks for.
    pub words: Vec<String>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            allow_nan: false,
            max_len: 8,
            consts: Vec::new(),
            words: Vec::new(),
        }
    }
}

/// How many of the source's integers join the edges, in the order they appear.
const MAX_CONSTS: usize = 40;

/// The integer literals in a source file, in the order they first appear: decimal, `0x`, `0o`
/// and `0b` ones, `a << b` of two literals, and char literals that are one escape
/// (`'\U0010FFFF'`, `'\u{D800}'`, `'\x80'`). Those up to 2 and those inside names (`t1`) and
/// floats are left out. It scans text, not syntax, so a number in a comment counts too.
pub fn source_ints(source: &str) -> Vec<i128> {
    let b = source.as_bytes();
    let mut out: Vec<i128> = Vec::new();
    let add = |n: i128, out: &mut Vec<i128>| {
        if n.abs() > 2 && n.abs() <= u64::MAX as i128 && !out.contains(&n) {
            out.push(n);
        }
    };
    let mut i = 0;
    while i < b.len() && out.len() < MAX_CONSTS {
        let c = b[i];
        if c == b'\'' && i + 2 < b.len() && b[i + 1] == b'\\' {
            if let Some((n, end)) = char_escape(b, i + 2)
                && end < b.len()
                && b[end] == b'\''
            {
                add(n, &mut out);
                i = end + 1;
                continue;
            }
            i += 1;
            continue;
        }
        if c.is_ascii_digit() && (i == 0 || !crate::source::is_ident_byte(b[i - 1])) {
            let Some((n, end)) = int_literal(b, i) else {
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'.')
                {
                    i += 1;
                }
                continue;
            };
            add(n, &mut out);
            // `a << b`: the value, since `1 << 7` names 128 as plainly as `0x80` does.
            let mut j = end;
            while j < b.len() && b[j] == b' ' {
                j += 1;
            }
            if j + 1 < b.len() && b[j] == b'<' && b[j + 1] == b'<' {
                j += 2;
                while j < b.len() && b[j] == b' ' {
                    j += 1;
                }
                if j < b.len()
                    && b[j].is_ascii_digit()
                    && let Some((sh, _)) = int_literal(b, j)
                    && sh < 64
                {
                    add(n << sh, &mut out);
                }
            }
            i = end;
            continue;
        }
        i += 1;
    }
    out
}

/// The short texts in quotes in a source file, in the order they first appear, with their escapes read. Text
/// in single quotes counts only as one character where the language has it so.
pub fn source_words(source: &str, single: bool) -> Vec<String> {
    const LONGEST: usize = 32;
    let mut out: Vec<String> = Vec::new();
    for line in source.lines() {
        let start = line.trim_start();
        if ["//", "#", "*", "/*", "--"]
            .iter()
            .any(|c| start.starts_with(c))
        {
            continue;
        }
        let b = line.as_bytes();
        let mut i = 0;
        while i < b.len() && out.len() < MAX_CONSTS {
            let quote = b[i];
            i += 1;
            if !matches!(quote, b'"' | b'\'' | b'`') {
                continue;
            }
            let Some((word, end)) = quoted(line, i, quote) else {
                continue;
            };
            let n = word.chars().count();
            if quote == b'\'' && single && n != 1 {
                continue;
            }
            i = end;
            if (1..=LONGEST).contains(&n) && !out.contains(&word) {
                out.push(word);
            }
        }
    }
    out
}

/// The text from `i` to the quote that ends it, and the index after that.
fn quoted(line: &str, mut i: usize, quote: u8) -> Option<(String, usize)> {
    let b = line.as_bytes();
    let mut out: Vec<u8> = Vec::new();
    while i < b.len() {
        match b[i] {
            c if c == quote => return Some((String::from_utf8(out).ok()?, i + 1)),
            b'\\' => {
                let c = *b.get(i + 1)?;
                let plain = match c {
                    b'n' => Some(b'\n'),
                    b't' => Some(b'\t'),
                    b'r' => Some(b'\r'),
                    b'0' => Some(0),
                    b'x' | b'u' | b'U' => None,
                    c => Some(c),
                };
                if let Some(c) = plain {
                    out.push(c);
                    i += 2;
                } else {
                    let (n, end) = char_escape(b, i + 1)?;
                    let c = char::from_u32(u32::try_from(n).ok()?)?;
                    out.extend(c.encode_utf8(&mut [0; 4]).bytes());
                    i = end;
                }
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    None
}

/// A literal starting at `i` and the index after it, or None for a float.
fn int_literal(b: &[u8], i: usize) -> Option<(i128, usize)> {
    let (radix, start) = if b[i] == b'0' && i + 1 < b.len() {
        match b[i + 1] {
            b'x' | b'X' => (16, i + 2),
            b'o' | b'O' => (8, i + 2),
            b'b' | b'B' if i + 2 < b.len() && matches!(b[i + 2], b'0' | b'1' | b'_') => (2, i + 2),
            _ => (10, i),
        }
    } else {
        (10, i)
    };
    let mut j = start;
    let mut n: i128 = 0;
    let mut digits = 0;
    while j < b.len() {
        let d = match (b[j] as char).to_digit(radix) {
            Some(d) => d,
            None if b[j] == b'_' => {
                j += 1;
                continue;
            }
            None => break,
        };
        n = n.checked_mul(radix as i128)?.checked_add(d as i128)?;
        digits += 1;
        j += 1;
    }
    if digits == 0 {
        return None;
    }
    if radix == 10 && j < b.len() && (b[j] == b'.' || b[j] == b'e' || b[j] == b'E') {
        let next = b.get(j + 1).copied().unwrap_or(b' ');
        if next.is_ascii_digit() || next == b'-' || next == b'+' {
            return None;
        }
    }
    // A type suffix such as `u32`, `L` or `ULL` belongs to the literal.
    while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') {
        j += 1;
    }
    Some((n, j))
}

/// The value of `\u{..}`, `\uXXXX`, `\UXXXXXXXX` or `\xHH` at `i` (after the backslash).
fn char_escape(b: &[u8], i: usize) -> Option<(i128, usize)> {
    let (from, len) = match *b.get(i)? {
        b'u' if b.get(i + 1) == Some(&b'{') => {
            let close = (i + 2..b.len()).find(|&k| b[k] == b'}')?;
            let n = i128::from_str_radix(std::str::from_utf8(&b[i + 2..close]).ok()?, 16).ok()?;
            return Some((n, close + 1));
        }
        b'u' => (i + 1, 4),
        b'U' => (i + 1, 8),
        b'x' => (i + 1, 2),
        _ => return None,
    };
    let text = std::str::from_utf8(b.get(from..from + len)?).ok()?;
    Some((i128::from_str_radix(text, 16).ok()?, from + len))
}

fn int_value(n: i128) -> Value {
    if n < 0 {
        Value::Number(Number::from(n as i64))
    } else {
        Value::Number(Number::from(n as u64))
    }
}

pub fn int_edges(k: IntKind) -> Vec<i128> {
    let (lo, hi) = (k.min(), k.max());
    let mut v = vec![0, 1, 2, 7, 10, 100, lo, lo + 1, hi, hi - 1, hi / 2];
    if k.signed() {
        v.extend([-1, -2, -10, -100, lo / 2]);
    }
    let mut seen = HashSet::new();
    v.into_iter()
        .filter(|n| *n >= lo && *n <= hi && seen.insert(*n))
        .collect()
}

const STRINGS: &[&str] = &[
    "",
    "a",
    "hello",
    "a@b",
    "@",
    "plain",
    "  spaced  out ",
    "UPPER lower",
    "tab\tand\nnewline",
    "ÄÖü",
    "日本語",
    "crab 🦀",
    "0123456789",
    "a,b,,c",
    "1,2",
    "-7,40",
    "3.5",
    "42",
];

const F64S: &[f64] = &[
    0.0,
    -0.0,
    1.0,
    -1.0,
    0.5,
    -2.5,
    std::f64::consts::PI,
    1e-300,
    5e-324,
    1e300,
    f64::MAX,
    f64::MIN,
    f64::INFINITY,
    f64::NEG_INFINITY,
];

fn edge_values(ty: &Ty, opts: &Options) -> Vec<Value> {
    match ty {
        Ty::Int(k) => {
            let mut v = int_edges(*k);
            for c in &opts.consts {
                for n in [*c, c - 1, c + 1] {
                    if n >= k.min() && n <= k.max() && !v.contains(&n) {
                        v.push(n);
                    }
                }
            }
            // A byte is often compared with a character.
            if *k == IntKind::U8 {
                for w in &opts.words {
                    if let [c] = w.as_bytes()
                        && !v.contains(&i128::from(*c))
                    {
                        v.push(i128::from(*c));
                    }
                }
            }
            v.into_iter().map(int_value).collect()
        }
        Ty::Bool => vec![Value::Bool(false), Value::Bool(true)],
        Ty::F64 => {
            let mut v: Vec<Value> = F64S.iter().map(|f| wire::f64_value(*f)).collect();
            if opts.allow_nan {
                v.push(wire::f64_value(f64::NAN));
            }
            v
        }
        Ty::Str { .. } => {
            let mut v: Vec<&str> = STRINGS.to_vec();
            v.extend(opts.words.iter().map(String::as_str));
            dedupe(v.into_iter().map(|s| Value::String(s.into())).collect())
        }
        Ty::List { elem, .. } => {
            let e = edge_values(elem, opts);
            let mut v = vec![Value::Array(vec![])];
            for x in e.iter().take(3) {
                v.push(Value::Array(vec![x.clone()]));
            }
            if e.len() >= 2 {
                v.push(Value::Array(e.iter().take(4).cloned().collect()));
                v.push(Value::Array(vec![e[1].clone(), e[0].clone(), e[1].clone()]));
            }
            if **elem == Ty::Int(IntKind::U8) {
                v.extend(opts.words.iter().filter(|w| w.len() > 1).map(|w| bytes(w)));
            }
            v
        }
        Ty::Option(inner) => {
            let mut v = vec![Value::Null];
            v.extend(edge_values(inner, opts).into_iter().take(4));
            v
        }
        Ty::Unit => vec![Value::Null],
        Ty::Char => {
            let mut v: Vec<char> = CHARS.to_vec();
            for w in &opts.words {
                let mut chars = w.chars();
                if let (Some(c), None) = (chars.next(), chars.next())
                    && !v.contains(&c)
                {
                    v.push(c);
                }
            }
            // A number the source names may be a code point it compares with.
            for c in &opts.consts {
                for n in [*c, c - 1, c + 1] {
                    if let Some(ch) = u32::try_from(n).ok().and_then(char::from_u32)
                        && !v.contains(&ch)
                    {
                        v.push(ch);
                    }
                }
            }
            v.into_iter()
                .map(|c| Value::String(c.to_string()))
                .collect()
        }
        Ty::Ref(t) | Ty::Var { stands: t, .. } => edge_values(t, opts),
        Ty::Array { elem, len } => {
            let e = edge_values(elem, opts);
            let mut v = Vec::new();
            for x in e.iter().take(4) {
                v.push(Value::Array(vec![x.clone(); *len]));
            }
            if *len > 1 && e.len() > 1 {
                v.push(Value::Array(
                    (0..*len).map(|i| e[i % e.len()].clone()).collect(),
                ));
                v.push(Value::Array(
                    (0..*len)
                        .map(|i| e[(len - 1 - i) % e.len()].clone())
                        .collect(),
                ));
            }
            dedupe(v)
        }
        Ty::Tuple(ts) => {
            let parts: Vec<Vec<Value>> = ts.iter().map(|t| edge_values(t, opts)).collect();
            combos(&parts, Value::Array)
        }
        Ty::Struct { fields, .. } => {
            let parts: Vec<Vec<Value>> = fields.iter().map(|(_, t)| edge_values(t, opts)).collect();
            combos(&parts, |items| {
                Value::Object(
                    fields
                        .iter()
                        .zip(items)
                        .map(|((f, _), x)| (f.clone(), x))
                        .collect(),
                )
            })
        }
        Ty::Enum { variants, .. } => {
            // Every variant, each with its fields' first edges and a few more.
            let mut v = Vec::new();
            for var in variants {
                if var.fields.is_empty() {
                    v.push(wire::enum_value(var, vec![]));
                    continue;
                }
                let parts: Vec<Vec<Value>> = var
                    .fields
                    .iter()
                    .map(|(_, t)| edge_values(t, opts))
                    .collect();
                v.extend(
                    combos(&parts, |items| wire::enum_value(var, items))
                        .into_iter()
                        .take(4),
                );
            }
            v
        }
        Ty::Result(ok, err) => {
            let mut v: Vec<Value> = edge_values(ok, opts)
                .into_iter()
                .take(4)
                .map(|x| serde_json::json!({"ok": x}))
                .collect();
            v.extend(
                edge_values(err, opts)
                    .into_iter()
                    .take(3)
                    .map(|x| serde_json::json!({"err": x})),
            );
            v
        }
    }
}

const CHARS: &[char] = &[
    'a',
    'Z',
    '0',
    ' ',
    '\n',
    '@',
    '\0',
    'é',
    'ß',
    '日',
    '🦀',
    '\u{7f}',
    '\u{d7ff}',
    '\u{e000}',
    '\u{10ffff}',
];

/// Each part's first edge, then each part across its edges with the others at their first.
fn combos(parts: &[Vec<Value>], make: impl Fn(Vec<Value>) -> Value) -> Vec<Value> {
    let first: Vec<Value> = parts.iter().map(|p| p[0].clone()).collect();
    let mut v = vec![make(first.clone())];
    for (i, p) in parts.iter().enumerate() {
        for x in p.iter().skip(1).take(6) {
            let mut items = first.clone();
            items[i] = x.clone();
            v.push(make(items));
        }
    }
    dedupe(v)
}

fn dedupe(v: Vec<Value>) -> Vec<Value> {
    let mut seen = HashSet::new();
    v.into_iter()
        .filter(|x| seen.insert(x.to_string()))
        .collect()
}

fn random_char(rng: &mut Rng) -> char {
    match rng.below(4) {
        0 | 1 => (b' ' + rng.below(95) as u8) as char,
        2 => CHARS[rng.below(CHARS.len() as u64) as usize],
        _ => loop {
            if let Some(c) = char::from_u32(rng.below(0x11_0000) as u32) {
                break c;
            }
        },
    }
}

/// Up to `max` bytes of UTF-8, half the time with something wrong: cut off, a byte changed, or
/// a sequence that looks like a character and isn't.
fn random_utf8(rng: &mut Rng, max: usize) -> Vec<u8> {
    // The first and last code points of each length, and those next to the surrogates.
    const EDGES: [u32; 10] = [
        0, 0x7F, 0x80, 0x7FF, 0x800, 0xD7FF, 0xE000, 0xFFFF, 0x1_0000, 0x10_FFFF,
    ];
    // Too long for what they say, a surrogate, past the last code point, one byte wrong, and bytes that
    // start nothing.
    const WRONG: [&[u8]; 11] = [
        &[0xC0, 0x80],
        &[0xC1, 0xBF],
        &[0xE0, 0x9F, 0xBF],
        &[0xF0, 0x8F, 0xBF, 0xBF],
        &[0xED, 0xA0, 0x80],
        &[0xF4, 0x90, 0x80, 0x80],
        &[0xF5, 0x80, 0x80, 0x80],
        &[0xE1, 0x80, 0x41],
        &[0xF1, 0x80, 0x80, 0x41],
        &[0xBF],
        &[0xFF],
    ];
    let mut out: Vec<u8> = Vec::new();
    let want = rng.below(max as u64 + 1) as usize;
    while out.len() < want {
        let c = if rng.chance(40) {
            char::from_u32(EDGES[rng.below(EDGES.len() as u64) as usize]).unwrap_or('a')
        } else {
            // As many of each length.
            let bits = [7, 11, 16, 20][rng.below(4) as usize];
            char::from_u32(rng.below(1 << bits) as u32).unwrap_or('é')
        };
        out.extend(c.encode_utf8(&mut [0; 4]).bytes());
    }
    let at = rng.below(out.len() as u64 + 1) as usize;
    match rng.below(6) {
        0 => out.truncate(at),
        1 if at < out.len() => out[at] = rng.below(256) as u8,
        2 => {
            let wrong = WRONG[rng.below(WRONG.len() as u64) as usize];
            out.splice(at..at, wrong.iter().copied());
        }
        _ => {}
    }
    out.truncate(max);
    out
}

pub fn random_value(ty: &Ty, rng: &mut Rng, opts: &Options) -> Value {
    match ty {
        Ty::Int(k) => {
            let (lo, hi) = (k.min(), k.max());
            let n = match rng.below(4) {
                // Small numbers find most bugs; wide ones find overflow.
                0 | 1 => rng.range(lo.max(-50), hi.min(50)),
                2 => rng.range(lo.max(-100_000), hi.min(100_000)),
                _ => rng.range(lo, hi),
            };
            int_value(n)
        }
        Ty::Bool => Value::Bool(rng.chance(50)),
        Ty::F64 => {
            let f = match rng.below(3) {
                0 => F64S[rng.below(F64S.len() as u64) as usize],
                1 => (rng.range(-1000, 1000) as f64) / 8.0,
                _ => f64::from_bits(rng.next()),
            };
            let f = if f.is_nan() && !opts.allow_nan {
                0.25
            } else {
                f
            };
            wire::f64_value(f)
        }
        Ty::Str { .. } => {
            if rng.chance(30) {
                return Value::String(
                    STRINGS[rng.below(STRINGS.len() as u64) as usize].to_string(),
                );
            }
            let len = rng.below(opts.max_len as u64 + 5) as usize;
            let alphabet: Vec<char> = "abcxyzABC019 @-_.,é🦀".chars().collect();
            let s: String = (0..len)
                .map(|_| alphabet[rng.below(alphabet.len() as u64) as usize])
                .collect();
            Value::String(s)
        }
        // Bytes are often text, and random ones hardly ever have a character of more than one byte.
        Ty::List { elem, .. } if **elem == Ty::Int(IntKind::U8) && rng.chance(30) => {
            let bytes = random_utf8(rng, opts.max_len);
            Value::Array(bytes.into_iter().map(|b| int_value(b as i128)).collect())
        }
        Ty::List { elem, .. } => {
            let len = rng.below(opts.max_len as u64 + 1) as usize;
            Value::Array((0..len).map(|_| random_value(elem, rng, opts)).collect())
        }
        Ty::Option(inner) => {
            if rng.chance(25) {
                Value::Null
            } else {
                random_value(inner, rng, opts)
            }
        }
        Ty::Unit => Value::Null,
        Ty::Char => Value::String(random_char(rng).to_string()),
        Ty::Ref(t) | Ty::Var { stands: t, .. } => random_value(t, rng, opts),
        Ty::Array { elem, len } => {
            Value::Array((0..*len).map(|_| random_value(elem, rng, opts)).collect())
        }
        Ty::Tuple(ts) => Value::Array(ts.iter().map(|t| random_value(t, rng, opts)).collect()),
        Ty::Struct { fields, .. } => Value::Object(
            fields
                .iter()
                .map(|(f, t)| (f.clone(), random_value(t, rng, opts)))
                .collect(),
        ),
        Ty::Enum { variants, .. } => {
            let var = &variants[rng.below(variants.len() as u64) as usize];
            let fields = var
                .fields
                .iter()
                .map(|(_, t)| random_value(t, rng, opts))
                .collect();
            wire::enum_value(var, fields)
        }
        Ty::Result(ok, err) => {
            if rng.chance(70) {
                serde_json::json!({"ok": random_value(ok, rng, opts)})
            } else {
                serde_json::json!({"err": random_value(err, rng, opts)})
            }
        }
    }
}

pub fn key(sig: &Signature, args: &[Value]) -> String {
    sig.params
        .iter()
        .zip(args)
        .map(|(p, a)| wire::encode(&p.ty, a).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\t")
}

/// Enumerate a small domain without building a Cartesian product in memory.
/// Each field takes one digit of the index, with its cardinality as the radix.
pub fn exhaustive(sig: &Signature) -> Option<impl Iterator<Item = Vec<Value>> + '_> {
    let size = sig.input_count()?;
    if size > 65_536 {
        return None;
    }
    Some((0..size).map(|i| product_at(sig.params.iter().map(|p| &p.ty), i)))
}

fn product_at<'a>(types: impl Iterator<Item = &'a Ty>, mut i: u128) -> Vec<Value> {
    types
        .map(|ty| {
            let size = ty.cardinality().expect("finite product");
            let value = value_at(ty, i % size);
            i /= size;
            value
        })
        .collect()
}

fn value_at(ty: &Ty, mut i: u128) -> Value {
    match ty {
        Ty::Bool => Value::Bool(i != 0),
        Ty::Int(k) => int_value(k.min() + i as i128),
        Ty::Unit => Value::Null,
        Ty::Ref(t) | Ty::Var { stands: t, .. } => value_at(t, i),
        Ty::Option(_) if i == 0 => Value::Null,
        Ty::Option(t) => value_at(t, i - 1),
        Ty::Result(ok, err) => {
            let n = ok.cardinality().expect("finite result");
            if i < n {
                serde_json::json!({"ok": value_at(ok, i)})
            } else {
                serde_json::json!({"err": value_at(err, i - n)})
            }
        }
        Ty::Tuple(ts) => Value::Array(product_at(ts.iter(), i)),
        Ty::Array { elem, len } => {
            Value::Array(product_at(std::iter::repeat_n(elem.as_ref(), *len), i))
        }
        Ty::Struct { fields, .. } => {
            let values = product_at(fields.iter().map(|(_, t)| t), i);
            Value::Object(
                fields
                    .iter()
                    .map(|(name, _)| name.clone())
                    .zip(values)
                    .collect(),
            )
        }
        Ty::Enum { variants, .. } => {
            for var in variants {
                let types = var.fields.iter().map(|(_, t)| t);
                let size = types
                    .clone()
                    .map(|t| t.cardinality().expect("finite variant"))
                    .product::<u128>();
                if i < size {
                    return wire::enum_value(var, product_at(types, i));
                }
                i -= size;
            }
            unreachable!("index within enum cardinality")
        }
        _ => unreachable!("only finite types with known cardinality"),
    }
}

/// `count` distinct argument lists: each parameter's edges against the others' first edge, a
/// sample of edge combinations, then random draws. The source's constants are edges too, and a
/// table has hundreds: the first two kinds take turns by parameter and leave room for the rest,
/// so that every parameter varies.
pub fn generate(sig: &Signature, count: usize, seed: u64, opts: &Options) -> Vec<Vec<Value>> {
    let mut rng = Rng::new(seed);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let edges: Vec<Vec<Value>> = sig
        .params
        .iter()
        .map(|p| edge_values(&p.ty, opts))
        .collect();
    let mut push = |args: Vec<Value>, out: &mut Vec<Vec<Value>>| {
        if out.len() < count && seen.insert(key(sig, &args)) {
            out.push(args);
        }
    };
    if sig.params.is_empty() {
        push(vec![], &mut out);
        return out;
    }
    // One parameter at a time across its edges.
    let longest = edges.iter().map(Vec::len).max().unwrap_or(0);
    'edges: for k in 0..longest {
        for (pi, e) in edges.iter().enumerate() {
            let Some(v) = e.get(k) else { continue };
            if out.len() * 2 >= count {
                break 'edges;
            }
            let args = edges
                .iter()
                .enumerate()
                .map(|(i, ei)| if i == pi { v.clone() } else { ei[0].clone() })
                .collect();
            push(args, &mut out);
        }
    }
    // Random combinations of edges.
    for _ in 0..count {
        if out.len() * 4 >= count * 3 {
            break;
        }
        let args = edges
            .iter()
            .map(|e| e[rng.below(e.len() as u64) as usize].clone())
            .collect();
        push(args, &mut out);
    }
    let mut attempts = 0;
    while out.len() < count && attempts < count * 20 {
        attempts += 1;
        let args = sig
            .params
            .iter()
            .map(|p| {
                if rng.chance(15) {
                    let e = edge_values(&p.ty, opts);
                    e[rng.below(e.len() as u64) as usize].clone()
                } else {
                    random_value(&p.ty, &mut rng, opts)
                }
            })
            .collect();
        push(args, &mut out);
    }
    out
}

/// Lists with each edge of their elements inside, which `generate` leaves to chance: alone, twice, and before
/// and after a plain one. Every other argument is as plain as it gets.
pub fn edges_in_lists(sig: &Signature, opts: &Options) -> Vec<Vec<Value>> {
    let plain: Vec<Value> = sig
        .params
        .iter()
        .map(|p| edge_values(&p.ty, opts).swap_remove(0))
        .collect();
    let mut out = Vec::new();
    for (i, p) in sig.params.iter().enumerate() {
        let mut ty = &p.ty;
        while let Ty::Ref(t) | Ty::Option(t) = ty {
            ty = t;
        }
        let Ty::List { elem, .. } = ty else { continue };
        let edges = edge_values(elem, opts);
        for x in &edges {
            let one = &edges[1.min(edges.len() - 1)];
            for list in [vec![x], vec![x, x], vec![x, one], vec![one, x]] {
                let mut args = plain.clone();
                args[i] = Value::Array(list.into_iter().cloned().collect());
                out.push(args);
            }
        }
    }
    out
}

/// Small changes to recorded inputs: one argument nudged at a time.
pub fn perturb(
    sig: &Signature,
    base: &[Vec<Value>],
    count: usize,
    seed: u64,
    opts: &Options,
) -> Vec<Vec<Value>> {
    let mut rng = Rng::new(seed.wrapping_mul(31).wrapping_add(7));
    let mut out = Vec::new();
    let mut seen: HashSet<String> = base.iter().map(|a| key(sig, a)).collect();
    if base.is_empty() || sig.params.is_empty() {
        return out;
    }
    let mut attempts = 0;
    while out.len() < count && attempts < count * 20 {
        attempts += 1;
        let mut args = base[rng.below(base.len() as u64) as usize].clone();
        let pi = rng.below(sig.params.len() as u64) as usize;
        args[pi] = nudge(&sig.params[pi].ty, &args[pi], &mut rng, opts);
        if seen.insert(key(sig, &args)) {
            out.push(args);
        }
    }
    out
}

fn nudge(ty: &Ty, v: &Value, rng: &mut Rng, opts: &Options) -> Value {
    match (ty, v) {
        (Ty::Int(k), Value::Number(n)) => {
            let x = n
                .as_i64()
                .map(|x| x as i128)
                .or_else(|| n.as_u64().map(|x| x as i128))
                .unwrap_or(0);
            let d = [1i128, -1, 2, -2, 10][rng.below(5) as usize];
            int_value((x + d).clamp(k.min(), k.max()))
        }
        (Ty::Bool, Value::Bool(b)) => Value::Bool(!b),
        (Ty::Str { .. }, Value::String(s)) => {
            let mut chars: Vec<char> = s.chars().collect();
            let extras = ['a', '@', ' ', 'Z', 'é', '0'];
            if !chars.is_empty() && rng.chance(40) {
                chars.remove(rng.below(chars.len() as u64) as usize);
            } else {
                let at = rng.below(chars.len() as u64 + 1) as usize;
                chars.insert(at, extras[rng.below(extras.len() as u64) as usize]);
            }
            Value::String(chars.into_iter().collect())
        }
        (Ty::List { elem, .. }, Value::Array(items)) => {
            let mut items = items.clone();
            if !items.is_empty() && rng.chance(40) {
                items.pop();
            } else if !items.is_empty() && rng.chance(50) {
                let i = rng.below(items.len() as u64) as usize;
                items[i] = nudge(elem, &items[i], rng, opts);
            } else {
                items.push(random_value(elem, rng, opts));
            }
            Value::Array(items)
        }
        (Ty::Option(inner), Value::Null) => random_value(inner, rng, opts),
        (Ty::Option(_), _) if rng.chance(30) => Value::Null,
        (Ty::Option(inner), other) => nudge(inner, other, rng, opts),
        (Ty::Ref(t), v) => nudge(t, v, rng, opts),
        (Ty::Char, Value::String(c)) => {
            let n = c.chars().next().map(|c| c as u32).unwrap_or(97);
            let d = [1i64, -1, 32, -32][rng.below(4) as usize];
            let m = (n as i64 + d).clamp(0, 0x10_ffff) as u32;
            Value::String(char::from_u32(m).unwrap_or('a').to_string())
        }
        (Ty::Array { elem, .. }, Value::Array(items)) if !items.is_empty() => {
            let mut items = items.clone();
            let i = rng.below(items.len() as u64) as usize;
            items[i] = nudge(elem, &items[i], rng, opts);
            Value::Array(items)
        }
        (Ty::Tuple(ts), Value::Array(items)) if items.len() == ts.len() => {
            let mut items = items.clone();
            let i = rng.below(items.len() as u64) as usize;
            items[i] = nudge(&ts[i], &items[i], rng, opts);
            Value::Array(items)
        }
        (Ty::Struct { fields, .. }, Value::Object(map)) => {
            let mut map = map.clone();
            let (f, t) = &fields[rng.below(fields.len() as u64) as usize];
            let old = map.get(f).cloned().unwrap_or(Value::Null);
            map.insert(f.clone(), nudge(t, &old, rng, opts));
            Value::Object(map)
        }
        (Ty::Result(ok, _), Value::Object(map)) if map.contains_key("ok") && rng.chance(70) => {
            serde_json::json!({"ok": nudge(ok, &map["ok"], rng, opts)})
        }
        _ => random_value(ty, rng, opts),
    }
}

fn bytes(w: &str) -> Value {
    Value::Array(w.bytes().map(|b| int_value(b.into())).collect())
}

/// One of the inputs with a few changes at once: larger ones than `perturb`'s, for a search that keeps what
/// got somewhere.
pub fn grow(
    sig: &Signature,
    kept: &[Vec<Value>],
    from: usize,
    rng: &mut Rng,
    opts: &Options,
) -> Vec<Value> {
    let mut args = kept[from].clone();
    let n = sig.params.len() as u64;
    let changes = 1 << rng.below(3);
    for _ in 0..changes {
        let i = rng.below(n) as usize;
        let other = &kept[rng.below(kept.len() as u64) as usize];
        // Two arguments of a type may have to agree, or an argument may come from another input.
        let j = rng.below(n) as usize;
        args[i] = match rng.below(10) {
            0 if i != j && sig.params[i].ty.owned() == sig.params[j].ty.owned() => args[j].clone(),
            1 => other[i].clone(),
            _ => change(&sig.params[i].ty, &args[i], &other[i], rng, opts),
        };
    }
    args
}

/// A text to put into another: one that the source names, or a number that it names or that is too large
/// for some type.
fn word(rng: &mut Rng, opts: &Options) -> String {
    const LARGE: [&str; 5] = ["256", "65536", "2147483648", "9223372036854775808", "-1"];
    let n = (opts.words.len() + opts.consts.len()) as u64;
    if n == 0 || rng.chance(20) {
        return if rng.chance(50) {
            LARGE[rng.below(LARGE.len() as u64) as usize].into()
        } else {
            rng.below(100).to_string()
        };
    }
    let i = rng.below(n) as usize;
    match opts.words.get(i) {
        Some(w) => w.clone(),
        None => opts.consts[i - opts.words.len()].to_string(),
    }
}

/// The text with one of the numbers in it written over by another, if it has any.
fn renumbered(text: &[u8], rng: &mut Rng, opts: &Options) -> Option<Vec<u8>> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (i, c) in text.iter().enumerate() {
        match runs.last_mut() {
            _ if !c.is_ascii_digit() => {}
            Some((_, end)) if *end == i => *end = i + 1,
            _ => runs.push((i, i + 1)),
        }
    }
    let (start, end) = *runs.get(rng.below(runs.len() as u64) as usize)?;
    let old: i128 = std::str::from_utf8(&text[start..end])
        .ok()?
        .parse()
        .unwrap_or(0);
    let new = match rng.below(4) {
        0 => old.saturating_add(1),
        1 => old.saturating_sub(1),
        2 if !opts.consts.is_empty() => {
            opts.consts[rng.below(opts.consts.len() as u64) as usize] + rng.range(-1, 1)
        }
        _ => 1 << rng.below(70),
    };
    let mut out = text[..start].to_vec();
    out.extend(new.to_string().bytes());
    out.extend(&text[end..]);
    Some(out)
}

/// The longest list or text that `change` makes.
const GROWN: usize = 300;

fn change(ty: &Ty, v: &Value, other: &Value, rng: &mut Rng, opts: &Options) -> Value {
    match (ty, v) {
        (Ty::Ref(t) | Ty::Var { stands: t, .. }, v) => change(t, v, other, rng, opts),
        (Ty::Option(t), v) if !v.is_null() && rng.chance(90) => {
            let other = if other.is_null() { v } else { other };
            change(t, v, other, rng, opts)
        }
        (Ty::Int(k), Value::Number(n)) => {
            let x: i128 = n.to_string().parse().unwrap_or(0);
            let y = match rng.below(5) {
                0 => x + rng.range(-16, 16),
                1 => x * 2,
                2 => x / 2,
                3 => x ^ (1 << rng.below(16)),
                _ => return one_of(edge_values(ty, opts), rng).unwrap_or(v.clone()),
            };
            int_value(y.clamp(k.min(), k.max()))
        }
        (Ty::Str { .. }, Value::String(s)) => {
            if let Some(new) = rng
                .chance(20)
                .then(|| renumbered(s.as_bytes(), rng, opts))
                .flatten()
            {
                return Value::String(String::from_utf8_lossy(&new).into_owned());
            }
            let items: Vec<char> = s.chars().collect();
            let others: Vec<char> = other.as_str().unwrap_or("").chars().collect();
            let word: Vec<char> = match rng.below(4) {
                0 => vec![random_char(rng)],
                1 => vec![(b' ' + rng.below(95) as u8) as char],
                _ => word(rng, opts).chars().collect(),
            };
            Value::String(rearranged(items, others, word, rng).into_iter().collect())
        }
        (Ty::List { elem, .. }, Value::Array(items)) => {
            if **elem == Ty::Int(IntKind::U8) && rng.chance(20) {
                let text: Vec<u8> = items
                    .iter()
                    .filter_map(|b| b.as_u64()?.try_into().ok())
                    .collect();
                if let Some(new) = renumbered(&text, rng, opts) {
                    return Value::Array(new.iter().map(|b| int_value((*b).into())).collect());
                }
            }
            if !items.is_empty() && rng.chance(30) {
                let mut items = items.clone();
                let i = rng.below(items.len() as u64) as usize;
                let with = items[rng.below(items.len() as u64) as usize].clone();
                items[i] = change(elem, &items[i], &with, rng, opts);
                return Value::Array(items);
            }
            let others = other.as_array().cloned().unwrap_or_default();
            let new = match rng.below(4) {
                0 => vec![random_value(elem, rng, opts)],
                1 | 2 if **elem == Ty::Int(IntKind::U8) => match bytes(&word(rng, opts)) {
                    Value::Array(v) => v,
                    _ => vec![],
                },
                _ => one_of(edge_values(elem, opts), rng).into_iter().collect(),
            };
            Value::Array(rearranged(items.clone(), others, new, rng))
        }
        (Ty::Array { elem, .. }, Value::Array(items)) if !items.is_empty() => {
            let mut items = items.clone();
            let i = rng.below(items.len() as u64) as usize;
            let with = items[rng.below(items.len() as u64) as usize].clone();
            items[i] = change(elem, &items[i], &with, rng, opts);
            Value::Array(items)
        }
        (Ty::Tuple(ts), Value::Array(items)) if items.len() == ts.len() => {
            let mut items = items.clone();
            let i = rng.below(items.len() as u64) as usize;
            let with = other.get(i).unwrap_or(&items[i]).clone();
            items[i] = change(&ts[i], &items[i], &with, rng, opts);
            Value::Array(items)
        }
        (Ty::Struct { fields, .. }, Value::Object(map)) if !fields.is_empty() => {
            let mut map = map.clone();
            let (f, t) = &fields[rng.below(fields.len() as u64) as usize];
            let old = map.get(f).cloned().unwrap_or(Value::Null);
            let with = other.get(f).unwrap_or(&old).clone();
            map.insert(f.clone(), change(t, &old, &with, rng, opts));
            Value::Object(map)
        }
        _ if rng.chance(50) => one_of(edge_values(ty, opts), rng).unwrap_or(v.clone()),
        _ => random_value(ty, rng, opts),
    }
}

fn one_of(mut from: Vec<Value>, rng: &mut Rng) -> Option<Value> {
    (!from.is_empty()).then(|| from.swap_remove(rng.below(from.len() as u64) as usize))
}

/// The items with a piece put in, taken out, written over or repeated, or with a piece of the others.
fn rearranged<T: Clone>(
    mut items: Vec<T>,
    others: Vec<T>,
    mut new: Vec<T>,
    rng: &mut Rng,
) -> Vec<T> {
    if rng.chance(10) {
        let times = 2 + rng.below(30) as usize;
        new = vec![new; times].concat();
    }
    let n = items.len();
    let at = rng.below(n as u64 + 1) as usize;
    let end = at + rng.below((n - at) as u64 + 1) as usize;
    match rng.below(8) {
        0 | 1 | 7 => {
            items.splice(at..at, new);
        }
        2 => {
            let over = (at + new.len()).min(n);
            items.splice(at..over, new);
        }
        3 => {
            items.drain(at..end);
        }
        4 => {
            let piece = items[at..end].to_vec();
            items.splice(at..at, piece);
        }
        5 => items = [items.clone(), items].concat(),
        _ => {
            let from = rng.below(others.len() as u64 + 1) as usize;
            items.splice(at..end, others[from..].to_vec());
        }
    }
    items.truncate(GROWN);
    items
}

/// Smaller values of the type, smallest first, to find the plainest input that still does something.
pub fn smaller(ty: &Ty, v: &Value) -> Vec<Value> {
    // A few elements of a long list are enough for one step.
    const EACH: usize = 12;
    let shorter = |n: usize| -> Vec<(usize, usize)> {
        let mut cuts = vec![(0, n)];
        if n > 1 {
            cuts.extend([(n / 2, n), (0, n / 2)]);
        }
        if n > EACH {
            let piece = n.div_ceil(8);
            cuts.extend((0..n).step_by(piece).map(|i| (i, (i + piece).min(n))));
        }
        cuts.extend((0..n.min(EACH)).map(|i| (i, i + 1)));
        cuts
    };
    let each = |items: &[Value], ty: &dyn Fn(usize) -> Ty| -> Vec<Value> {
        let mut out = Vec::new();
        for (i, x) in items.iter().enumerate().take(EACH) {
            for y in smaller(&ty(i), x) {
                let mut items = items.to_vec();
                items[i] = y;
                out.push(Value::Array(items));
            }
        }
        out
    };
    let mut out: Vec<Value> = match (ty, v) {
        (Ty::Int(_), Value::Number(n)) => {
            let x: i128 = n.to_string().parse().unwrap_or(0);
            // Toward 0 by all of it, half of it, a quarter of it and so on, down to 1.
            let mut out = Vec::new();
            let mut step = x;
            while step != 0 {
                out.push(int_value(x - step));
                step /= 2;
            }
            out
        }
        (Ty::Bool, Value::Bool(true)) => vec![Value::Bool(false)],
        (Ty::F64, v) => match wire::f64_of(v) {
            Ok(x) if x != 0.0 => [0.0, 1.0, x.trunc(), (x / 2.0).trunc()]
                .into_iter()
                .filter(|y| y.abs() < x.abs() || (y.abs() == x.abs() && x < 0.0 && *y > x))
                .map(wire::f64_value)
                .collect(),
            _ => vec![],
        },
        (Ty::Char, Value::String(s)) if s != "a" => vec!["a".into()],
        (Ty::Str { .. }, Value::String(s)) => {
            let chars: Vec<char> = s.chars().collect();
            let mut out: Vec<Value> = Vec::new();
            for (a, b) in shorter(chars.len()) {
                let rest = chars[..a].iter().chain(&chars[b..]);
                out.push(rest.collect::<String>().into());
            }
            for i in 0..chars.len().min(EACH) {
                if chars[i] != 'a' {
                    let mut plain = chars.clone();
                    plain[i] = 'a';
                    out.push(plain.into_iter().collect::<String>().into());
                }
            }
            out.retain(|x| x != v);
            out
        }
        (Ty::List { elem, .. }, Value::Array(items)) => {
            let mut out: Vec<Value> = if items.is_empty() {
                vec![]
            } else {
                shorter(items.len())
                    .into_iter()
                    .map(|(a, b)| Value::Array([&items[..a], &items[b..]].concat()))
                    .collect()
            };
            out.extend(each(items, &|_| (**elem).clone()));
            out
        }
        (Ty::Array { elem, .. }, Value::Array(items)) => each(items, &|_| (**elem).clone()),
        (Ty::Tuple(ts), Value::Array(items)) if items.len() == ts.len() => {
            each(items, &|i| ts[i].clone())
        }
        (Ty::Option(inner), v) if !v.is_null() => {
            let mut out = vec![Value::Null];
            out.extend(smaller(inner, v));
            out
        }
        (Ty::Struct { fields, .. }, Value::Object(map)) => fields
            .iter()
            .flat_map(|(f, t)| {
                let old = map.get(f).cloned().unwrap_or(Value::Null);
                smaller(t, &old).into_iter().map(|x| {
                    let mut m = map.clone();
                    m.insert(f.clone(), x);
                    Value::Object(m)
                })
            })
            .collect(),
        (Ty::Ref(t), v) => smaller(t, v),
        _ => vec![],
    };
    let mut seen = HashSet::new();
    out.retain(|x| x != v && seen.insert(x.to_string()));
    out
}

/// Other values of the type, near `v` or as plain as a lazy program's: what a wrong answer looks like.
pub fn near(ty: &Ty, v: &Value) -> Vec<Value> {
    let opts = Options::default();
    let plain = |t: &Ty| edge_values(t, &opts).into_iter().take(2);
    let mut out: Vec<Value> = match (ty, v) {
        (Ty::Int(k), Value::Number(n)) => {
            let x: i128 = n.to_string().parse().unwrap_or(0);
            [x + 1, x - 1, 0, k.max()]
                .into_iter()
                .filter(|y| (k.min()..=k.max()).contains(y))
                .map(int_value)
                .collect()
        }
        (Ty::Bool, Value::Bool(b)) => vec![Value::Bool(!b)],
        (Ty::Str { .. }, Value::String(s)) => {
            let mut less = s.clone();
            less.pop();
            vec![less.into(), format!("{s}a").into(), "".into()]
        }
        (Ty::List { elem, .. }, Value::Array(items)) => {
            let mut out = vec![Value::Array(
                items[..items.len().saturating_sub(1)].to_vec(),
            )];
            if let Some(other) = items.last().and_then(|x| near(elem, x).into_iter().next()) {
                let mut changed = items.clone();
                *changed.last_mut().expect("it has a last item") = other;
                out.push(Value::Array(changed));
            }
            for x in plain(elem).take(1) {
                let mut more = items.clone();
                more.push(x);
                out.push(Value::Array(more));
            }
            let mut turned = items.clone();
            turned.reverse();
            out.push(Value::Array(turned));
            out.push(Value::Array(vec![]));
            out
        }
        (Ty::Array { elem, .. }, Value::Array(items)) => one_changed(items, |_| elem),
        (Ty::Tuple(ts), Value::Array(items)) if items.len() == ts.len() => {
            one_changed(items, |i| &ts[i])
        }
        (Ty::Option(inner), Value::Null) => plain(inner).collect(),
        (Ty::Option(inner), v) => {
            let mut out = vec![Value::Null];
            out.extend(near(inner, v));
            out
        }
        (Ty::Result(ok, err), Value::Object(map)) => match map.get("ok") {
            Some(x) => {
                let mut out: Vec<Value> = plain(err)
                    .take(1)
                    .map(|e| serde_json::json!({"err": e}))
                    .collect();
                out.extend(
                    near(ok, x)
                        .into_iter()
                        .map(|x| serde_json::json!({"ok": x})),
                );
                out
            }
            None => plain(ok).map(|x| serde_json::json!({"ok": x})).collect(),
        },
        (Ty::Struct { fields, .. }, Value::Object(map)) => fields
            .iter()
            .flat_map(|(f, t)| {
                let old = map.get(f).cloned().unwrap_or(Value::Null);
                near(t, &old).into_iter().take(2).map(|x| {
                    let mut m = map.clone();
                    m.insert(f.clone(), x);
                    Value::Object(m)
                })
            })
            .collect(),
        (Ty::Ref(t), v) => near(t, v),
        _ => edge_values(ty, &opts).into_iter().take(4).collect(),
    };
    let mut seen = HashSet::new();
    out.retain(|x| !crate::wire::same(ty, x, v) && seen.insert(x.to_string()));
    out
}

/// The items with one of them changed, each in turn.
fn one_changed<'a>(items: &[Value], ty: impl Fn(usize) -> &'a Ty) -> Vec<Value> {
    let others: Vec<Vec<Value>> = items
        .iter()
        .enumerate()
        .map(|(i, x)| near(ty(i), x))
        .collect();
    let mut out = Vec::new();
    for k in 0..2 {
        for (i, o) in others.iter().enumerate() {
            if let Some(x) = o.get(k) {
                let mut items = items.to_vec();
                items[i] = x.clone();
                out.push(Value::Array(items));
            }
        }
    }
    out
}

/// Texts that programs trip on: empty input, a lone newline, no final newline, blank lines,
/// tabs, Unicode, numbers, CSV and a long line.
const PROGRAM_EDGES: &[&str] = &[
    "",
    "\n",
    "a",
    "a\n",
    "hello world\n",
    "hello world",
    "one\ntwo\nthree\n",
    "one\n\nthree\n",
    "\n\n\n",
    "  leading and trailing  \n",
    "tab\tseparated\tvalues\n",
    "1\n2\n3\n",
    "-5\n0\n42\n",
    "3.5\n",
    "name,qty\nwidget,3\ngadget,0\n",
    "héllo wörld\n",
    "日本語のテキスト\n",
    "emoji 🦀\n",
    "UPPER lower MiXeD\n",
    "the the the\n",
    "x\r\ny\r\n",
    "a\rb\n",
    "v\u{b}t f\u{c}f\n",
    "no\u{a0}break\n",
    "a,b;c|d\n",
];

const WORDS: &[&str] = &[
    "a", "the", "rattle", "proof", "zero", "one", "two", "10", "-3", "x", "hello", "world", "é",
    "日本", "foo,bar", "  ", "\t", "end", "42", "0", "\r", "-", "--x", "a=b",
];

/// A random text of a few lines of words.
pub fn random_text(rng: &mut Rng) -> String {
    let lines = rng.below(6) as usize;
    let mut s = String::new();
    for _ in 0..lines {
        let words = rng.below(5) as usize;
        for w in 0..words {
            if w > 0 {
                s.push(' ');
            }
            s.push_str(WORDS[rng.below(WORDS.len() as u64) as usize]);
        }
        s.push('\n');
    }
    if !s.is_empty() && rng.chance(20) {
        s.pop();
    }
    s
}

fn program_case(shape: Shape, text: &str, args: &[String]) -> Vec<Value> {
    let case = vec![
        Value::String(text.to_string()),
        Value::Array(args.iter().map(|a| Value::String(a.clone())).collect()),
    ];
    program::as_given(shape, case)
}

/// Inputs that aren't text: bytes that are never UTF-8, a character cut short, a mark of byte
/// order, zeros, and every byte once.
fn byte_edges() -> Vec<Vec<u8>> {
    vec![
        b"\0".to_vec(),
        b"a\0b\n".to_vec(),
        b"\xff".to_vec(),
        b"\xff\xfe \x80\n".to_vec(),
        b"caf\xe9 au lait\n".to_vec(),
        "日本".as_bytes()[..5].to_vec(),
        b"\xef\xbb\xbfa,b\n".to_vec(),
        b"\xa0\x85\n".to_vec(),
        (0..=255).collect(),
    ]
}

/// Inputs for a whole program: each edge text with each argument list, then random texts.
pub fn program_inputs(
    shape: Shape,
    arg_sets: &[Vec<String>],
    count: usize,
    seed: u64,
) -> Vec<Vec<Value>> {
    if shape.files {
        return files_inputs(arg_sets, count, seed);
    }
    let no_args = [Vec::new()];
    let sets: &[Vec<String>] = if arg_sets.is_empty() {
        &no_args
    } else {
        arg_sets
    };
    let mut rng = Rng::new(seed);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut push = |case: Vec<Value>, out: &mut Vec<Vec<Value>>| {
        if out.len() < count && seen.insert(serde_json::to_string(&case).unwrap_or_default()) {
            out.push(case);
        }
    };
    // Edges outermost, so that even a short recording tries every argument list.
    for t in PROGRAM_EDGES {
        for set in sets {
            push(program_case(shape, t, set), &mut out);
        }
    }
    let raw = |bytes: Vec<u8>, set: &[String]| {
        let mut case = program_case(shape, "", set);
        case[0] = program::value_of(bytes, shape).unwrap_or_default();
        case
    };
    if shape.bytes {
        for b in byte_edges() {
            for set in sets {
                push(raw(b.clone(), set), &mut out);
            }
        }
    }
    let mut attempts = 0;
    while out.len() < count && attempts < count * 20 {
        attempts += 1;
        let set = &sets[rng.below(sets.len() as u64) as usize];
        let mut text = random_text(&mut rng).into_bytes();
        if shape.bytes && rng.below(2) == 0 {
            // Any byte may turn up in the text.
            for _ in 0..=rng.below(4) {
                let at = rng.below(text.len() as u64 + 1) as usize;
                text.insert(at, rng.below(256) as u8);
            }
        }
        push(raw(text, set), &mut out);
    }
    out
}

/// The arguments that may name a file in a case's folder: not options, `-` or a path that leaves it.
fn file_names(args: &[String]) -> Vec<&String> {
    let mut out: Vec<&String> = Vec::new();
    for a in args {
        let inside = std::path::Path::new(a)
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)));
        if inside && !a.is_empty() && !a.starts_with('-') && !a.ends_with('/') && !out.contains(&a)
        {
            out.push(a);
        }
    }
    out
}

/// Inputs for a program that reads files: stdin, a file for each argument that can name one, and
/// the arguments. Files are also missing, or folders.
fn files_inputs(arg_sets: &[Vec<String>], count: usize, seed: u64) -> Vec<Vec<Value>> {
    let shape = Shape::new(true, true, true);
    let usual: Vec<Vec<String>> = ["", "a.txt", "a.txt b.txt", "a.txt - b.txt", "a.txt a.txt"]
        .iter()
        .map(|s| s.split_whitespace().map(String::from).collect())
        .collect();
    let sets = if arg_sets.is_empty() {
        &usual
    } else {
        arg_sets
    };
    let edges: Vec<Vec<u8>> = PROGRAM_EDGES
        .iter()
        .map(|t| t.as_bytes().to_vec())
        .chain(byte_edges())
        .collect();
    let mut rng = Rng::new(seed);
    let mut seen = HashSet::new();
    let mut out: Vec<Vec<Value>> = Vec::new();
    let bytes = |b: &[u8]| program::value_of(b.to_vec(), shape).unwrap_or_default();
    let holds = |b: &[u8]| serde_json::json!({"ok": bytes(b)});
    let mut push = |names: &[&String], first: Value, holds: Vec<Value>, args: &[String]| {
        let mut files = vec![serde_json::json!([bytes(b"-"), first])];
        for (n, h) in names.iter().zip(holds) {
            files.push(serde_json::json!([bytes(n.as_bytes()), h]));
        }
        let args: Vec<Value> = args.iter().map(|a| bytes(a.as_bytes())).collect();
        let case = vec![Value::Array(files), Value::Array(args)];
        if out.len() < count && seen.insert(serde_json::to_string(&case).unwrap_or_default()) {
            out.push(case);
        }
        out.len()
    };
    let edge = |k: usize| holds(&edges[k % edges.len()]);
    // Each file missing, and each a folder.
    for (k, set) in sets.iter().enumerate() {
        let names = file_names(set);
        for gone in 0..names.len() {
            for error in [program::MISSING, program::FOLDER] {
                let all = (0..names.len()).map(|i| {
                    if i == gone {
                        serde_json::json!({"err": error})
                    } else {
                        edge(k + i + 4)
                    }
                });
                push(&names, edge(k), all.collect(), set);
            }
        }
    }
    for k in 0..edges.len() {
        for set in sets {
            let names = file_names(set);
            let all = (0..names.len()).map(|i| edge(k + i * 7)).collect();
            push(
                &names,
                edge(k + if names.is_empty() { 0 } else { 3 }),
                all,
                set,
            );
        }
    }
    let mut attempts = 0;
    let mut have = 0;
    while have < count && attempts < count * 20 {
        attempts += 1;
        let mut args = sets[rng.below(sets.len() as u64) as usize].clone();
        if rng.below(4) == 0 {
            args_edited(&mut args, "-".into(), &mut rng);
        }
        let words = args.clone();
        let some = |rng: &mut Rng| {
            let mut text = random_text(rng).into_bytes();
            for _ in 0..rng.below(3) {
                // What the arguments ask about turns up in the files.
                if words.is_empty() {
                    break;
                }
                let at = rng.below(text.len() as u64 + 1) as usize;
                let word = &words[rng.below(words.len() as u64) as usize];
                text.splice(at..at, word.bytes());
            }
            if rng.below(3) == 0 {
                let at = rng.below(text.len() as u64 + 1) as usize;
                text.insert(at, rng.below(256) as u8);
            }
            holds(&text)
        };
        let names = file_names(&args);
        let first = some(&mut rng);
        let all = names
            .iter()
            .map(|_| match rng.below(14) {
                0 => serde_json::json!({"err": program::MISSING}),
                1 => serde_json::json!({"err": program::FOLDER}),
                _ => some(&mut rng),
            })
            .collect();
        have = push(&names, first, all, &args);
    }
    out
}

/// Arguments with one dropped, doubled or moved, or with `new` among them.
fn args_edited<T: Clone>(args: &mut Vec<T>, new: T, rng: &mut Rng) {
    let at = rng.below(args.len() as u64 + 1) as usize;
    if at == args.len() {
        args.push(new);
        return;
    }
    match rng.below(4) {
        0 => {
            args.remove(at);
        }
        1 => args.insert(at, args[at].clone()),
        2 => {
            let one = args.remove(at);
            args.insert(rng.below(args.len() as u64 + 1) as usize, one);
        }
        _ => args.insert(at, new),
    }
}

/// A case's files or arguments, with one changed.
fn files_edited(case: &mut [Value], rng: &mut Rng) {
    let shape = Shape::new(true, true, true);
    let dash = Value::Array(vec![Value::from(45)]);
    if let (0, Some(args)) = (rng.below(4), case[1].as_array_mut()) {
        args_edited(args, dash, rng);
        return;
    }
    let Some(files) = case[0].as_array_mut().filter(|f| !f.is_empty()) else {
        return;
    };
    let at = rng.below(files.len() as u64) as usize;
    let file = &mut files[at];
    let is_stdin = file[0] == dash;
    file[1] = match (rng.below(8), file[1].get("ok")) {
        (0, _) if !is_stdin => serde_json::json!({"err": program::MISSING}),
        (1, _) if !is_stdin => serde_json::json!({"err": program::FOLDER}),
        (_, Some(bytes)) => {
            serde_json::json!({"ok": edited(program::bytes_of(bytes), shape, rng)})
        }
        _ => serde_json::json!({"ok": edited(b"a line\n".to_vec(), shape, rng)}),
    };
}

/// A small change to a text: a line dropped, doubled, swapped or edited.
fn edited(given: Vec<u8>, shape: Shape, rng: &mut Rng) -> Value {
    // Bytes change as characters do, each standing for one.
    let text: String = if shape.bytes {
        given.iter().map(|b| *b as char).collect()
    } else {
        String::from_utf8(given).unwrap_or_default()
    };
    let mut lines: Vec<String> = text.split_inclusive('\n').map(String::from).collect();
    match rng.below(7) {
        0 if !lines.is_empty() => {
            lines.remove(rng.below(lines.len() as u64) as usize);
        }
        1 if !lines.is_empty() => {
            let i = rng.below(lines.len() as u64) as usize;
            let l = lines[i].clone();
            let l = if l.ends_with('\n') {
                l
            } else {
                format!("{l}\n")
            };
            lines.insert(i, l);
        }
        2 if lines.len() > 1 => {
            let i = rng.below(lines.len() as u64 - 1) as usize;
            let (a, b) = (lines[i].clone(), lines[i + 1].clone());
            let a_nl = a.ends_with('\n');
            lines[i] = if b.ends_with('\n') {
                b
            } else {
                format!("{b}\n")
            };
            lines[i + 1] = if a_nl {
                a
            } else {
                a.trim_end_matches('\n').to_string()
            };
        }
        3 => {
            let joined: String = lines.concat();
            lines = vec![match joined.strip_suffix('\n') {
                Some(s) => s.to_string(),
                None => format!("{joined}\n"),
            }];
        }
        4 => {
            let w = WORDS[rng.below(WORDS.len() as u64) as usize];
            lines.push(format!("{w}\n"));
        }
        _ => {
            let mut chars: Vec<char> = lines.concat().chars().collect();
            if !chars.is_empty() {
                let i = rng.below(chars.len() as u64) as usize;
                chars[i] = ['x', '0', ' ', '\n', 'é', '9'][rng.below(6) as usize];
            }
            lines = vec![chars.into_iter().collect()];
        }
    }
    let text = lines.concat();
    if shape.bytes {
        let mut bytes = Vec::new();
        for c in text.chars() {
            match u8::try_from(c) {
                Ok(b) => bytes.push(b),
                Err(_) => bytes.extend(c.to_string().into_bytes()),
            }
        }
        program::value_of(bytes, shape).unwrap_or_default()
    } else {
        Value::String(text)
    }
}

/// Small changes to recorded program inputs: a line dropped, doubled, swapped or edited, the
/// final newline toggled, or a character changed.
pub fn program_perturb(
    shape: Shape,
    base: &[Vec<Value>],
    count: usize,
    seed: u64,
) -> Vec<Vec<Value>> {
    let mut rng = Rng::new(seed.wrapping_mul(31).wrapping_add(7));
    let mut seen: HashSet<String> = base
        .iter()
        .map(|a| serde_json::to_string(a).unwrap_or_default())
        .collect();
    let mut out = Vec::new();
    if base.is_empty() {
        return out;
    }
    let mut attempts = 0;
    while out.len() < count && attempts < count * 20 {
        attempts += 1;
        let case = &base[rng.below(base.len() as u64) as usize];
        let mut new = case.clone();
        if shape.files {
            files_edited(&mut new, &mut rng);
        } else {
            let given = case.first().map(program::bytes_of).unwrap_or_default();
            new[0] = edited(given, shape, &mut rng);
        }
        if seen.insert(serde_json::to_string(&new).unwrap_or_default()) {
            out.push(new);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn source_integers_join_the_edges() {
        let src = r#"const (
	MaxRune   = '\U0010FFFF' // Maximum valid Unicode code point.
	surrogateMin = 0xD800
	t2 = 0b11000000
	rune1Max = 1<<7 - 1
)
x = 3.25 + t1 + 1e9 + 0o17 + 1_000u32 + '\u{DFFF}' + 0x80 // 0x80 again
"#;
        assert_eq!(
            source_ints(src),
            [0x10FFFF, 0xD800, 0b1100_0000, 128, 7, 0o17, 1000, 0xDFFF]
        );
        let opts = Options {
            consts: source_ints(src),
            ..Options::default()
        };
        let e = edge_values(&Ty::Int(IntKind::I32), &opts);
        for n in [0xD7FF, 0xD800, 0xD801, 0x10FFFF, 0x110000, 127, 129] {
            assert!(e.contains(&int_value(n)), "{n:#x} in {e:?}");
        }
        let e = edge_values(&Ty::Int(IntKind::U8), &opts);
        assert!(!e.contains(&int_value(0xD800)));
    }

    #[test]
    fn source_words_join_the_edges() {
        let src = "// \"not this\"\nif s == \"key=\" || c == 'x' || t == \"a\\n\" {\n";
        assert_eq!(source_words(src, true), ["key=", "x", "a\n"]);
        let opts = Options {
            words: source_words(src, true),
            ..Options::default()
        };
        let text = edge_values(&Ty::Str { borrowed: true }, &opts);
        assert!(text.contains(&json!("key=")), "{text:?}");
    }

    #[test]
    fn grown_inputs_keep_their_types_and_change_a_number() {
        let sig = Signature::parse("fn f(s: &str, b: &[u8], n: i8) -> u8").unwrap();
        let opts = Options::default();
        let kept = [
            vec![json!("a=9;"), json!([1, 2]), json!(127)],
            vec![json!("\u{e9}"), json!([]), json!(-128)],
        ];
        let mut rng = Rng::new(3);
        for i in 0..2000 {
            let args = grow(&sig, &kept, i % 2, &mut rng, &opts);
            assert!(args[0].is_string());
            let bytes = args[1].as_array().unwrap();
            assert!(bytes.iter().all(|b| b.as_u64().is_some_and(|b| b < 256)));
            assert!(i8::try_from(args[2].as_i64().unwrap()).is_ok());
        }
        let numbers: HashSet<Vec<u8>> = (0..200)
            .filter_map(|_| renumbered(b"a=9;", &mut rng, &opts))
            .collect();
        assert!(numbers.contains(b"a=10;".as_slice()) && numbers.contains(b"a=8;".as_slice()));
        assert_eq!(renumbered(b"none", &mut rng, &opts), None);
    }

    #[test]
    fn a_table_of_constants_leaves_room_for_every_parameter() {
        let sig = Signature::parse("fn mix(a: i32, b: i32, c: u64) -> i64").unwrap();
        let opts = Options {
            consts: (1..200).map(|n| n * 7919).collect(),
            ..Options::default()
        };
        let all = generate(&sig, 200, 1, &opts);
        assert_eq!(all.len(), 200);
        for i in 0..3 {
            let distinct: HashSet<String> = all.iter().map(|a| a[i].to_string()).collect();
            assert!(distinct.len() > 80, "parameter {i}: {}", distinct.len());
        }
    }

    #[test]
    fn deterministic_and_in_range() {
        let sig = Signature::parse("fn f(a: u8, b: &str, c: &[i16]) -> u8").unwrap();
        let a = generate(&sig, 120, 1, &Options::default());
        let b = generate(&sig, 120, 1, &Options::default());
        assert_eq!(a, b);
        assert_eq!(a.len(), 120);
        for args in &a {
            let n = args[0].as_u64().unwrap();
            assert!(n <= 255);
            for x in args[2].as_array().unwrap() {
                let x = x.as_i64().unwrap();
                assert!((-32768..=32767).contains(&x));
            }
        }
        let c = generate(&sig, 120, 2, &Options::default());
        assert_ne!(a, c);
    }

    #[test]
    fn perturbations_are_new() {
        let sig = Signature::parse("fn f(a: u32) -> u32").unwrap();
        let base = generate(&sig, 10, 1, &Options::default());
        let p = perturb(&sig, &base, 10, 9, &Options::default());
        assert!(!p.is_empty());
        for x in &p {
            assert!(!base.contains(x));
        }
    }

    #[test]
    fn new_types_generate_valid_values() {
        let env = crate::sig::parse_structs("struct P { x: u8, tag: Option<char> }");
        let sig = Signature::parse_with(
            "fn f(a: (u8, char), b: [i8; 3], c: Result<u8, String>, p: &P, v: &mut Vec<u8>) -> u8",
            &env,
        )
        .unwrap();
        let cases = generate(&sig, 200, 4, &Options::default());
        assert_eq!(cases.len(), 200);
        for args in &cases {
            for (p, a) in sig.params.iter().zip(args) {
                let w = wire::encode(&p.ty, a).unwrap();
                assert!(wire::same(&p.ty, a, &wire::decode(&p.ty, &w).unwrap()));
            }
        }
        for args in perturb(&sig, &cases, 50, 5, &Options::default()) {
            for (p, a) in sig.params.iter().zip(&args) {
                wire::encode(&p.ty, a).unwrap();
            }
        }
    }

    #[test]
    fn no_nan_unless_allowed() {
        let sig = Signature::parse("fn f(a: f64) -> f64").unwrap();
        for args in generate(&sig, 300, 3, &Options::default()) {
            assert!(!wire::f64_of(&args[0]).unwrap().is_nan());
        }
    }

    #[test]
    fn byte_lists_are_often_text() {
        let sig = Signature::parse("fn count(p: &[u8]) -> i64").unwrap();
        let texts: Vec<Vec<u8>> = generate(&sig, 200, 1, &Options::default())
            .iter()
            .map(|args| serde_json::from_value(args[0].clone()).unwrap())
            .collect();
        let long = |n: usize| {
            texts
                .iter()
                .filter_map(|t| std::str::from_utf8(t).ok())
                .any(|t| t.chars().any(|c| c.len_utf8() == n))
        };
        assert!((1..=4).all(long));
        assert!(texts.iter().any(|t| std::str::from_utf8(t).is_err()));
    }

    #[test]
    fn smaller_values_end() {
        let sig = Signature::parse("fn f(a: &[i32], s: &str, t: (u8, Option<i64>), x: f64) -> u8")
            .unwrap();
        for args in generate(&sig, 60, 5, &Options::default()) {
            for (p, v) in sig.params.iter().zip(args) {
                // The first of them again and again gets to nothing, and the last of them too.
                for last in [false, true] {
                    let mut v = v.clone();
                    let mut steps = 0;
                    loop {
                        let mut less = smaller(&p.ty, &v);
                        for x in &less {
                            wire::encode(&p.ty, x).unwrap();
                        }
                        let Some(x) = (if last {
                            less.pop()
                        } else {
                            less.drain(..).next()
                        }) else {
                            break;
                        };
                        v = x;
                        steps += 1;
                        assert!(steps < 20_000, "{v}");
                        if steps > 200 && last {
                            break;
                        }
                    }
                }
            }
        }
        let got = smaller(&Ty::Int(IntKind::I32), &Value::from(-5));
        assert_eq!(got, [0, -3, -4].map(Value::from));
    }

    #[test]
    fn a_program_of_bytes_gets_more_than_text() {
        let shape = Shape {
            bytes: true,
            ..Shape::default()
        };
        let sets = [vec!["-l".to_string()], vec![]];
        let text = |c: &Vec<Value>| String::from_utf8(program::bytes_of(&c[0])).is_ok();
        let cases = program_inputs(shape, &sets, 200, 3);
        assert_eq!(cases.len(), 200);
        assert!(cases.iter().filter(|c| !text(c)).count() > 20);
        assert!(cases.iter().any(|c| program::bytes_of(&c[0]).contains(&0)));
        assert_eq!(cases[0][1], serde_json::json!([[45, 108]]));
        let changed = program_perturb(shape, &cases, 100, 3);
        assert_eq!(changed.len(), 100);
        assert!(changed.iter().any(|c| !text(c)));
        // A user may write a program's bytes as text.
        let given = program::as_given(shape, vec!["a\n".into(), serde_json::json!(["-c"])]);
        assert_eq!(
            given,
            [serde_json::json!([97, 10]), serde_json::json!([[45, 99]])]
        );
        // Text programs get the same inputs as ever.
        let plain = program_inputs(Shape::default(), &sets, 200, 3);
        assert!(plain.iter().all(|c| c[0].is_string()));
    }

    #[test]
    fn a_program_of_files_gets_files() {
        let shape = Shape::new(false, false, true);
        assert!(shape.bytes && shape.errors);
        let sets = [vec![
            "the".to_string(),
            "a.txt".into(),
            "../b".into(),
            "-n".into(),
        ]];
        assert_eq!(file_names(&sets[0]), ["the", "a.txt"]);
        let cases = program_inputs(shape, &sets, 200, 3);
        assert_eq!(cases.len(), 200);
        let sig = crate::sig::Signature::parse(&shape.signature("tool")).unwrap();
        assert_eq!(Shape::of(&sig), shape);
        let changed = program_perturb(shape, &cases, 100, 3);
        assert_eq!(changed.len(), 100);
        let has = |what: &str| cases.iter().any(|c| c[0].to_string().contains(what));
        assert!(has(r#"{"err":2}"#) && has(r#"{"err":21}"#));
        for case in cases.iter().chain(&changed) {
            for (p, v) in sig.params.iter().zip(case) {
                crate::wire::encode(&p.ty, v).unwrap();
            }
        }
        // A user may write the files as an object of texts, or stdin alone.
        let given = |v| program::as_given(shape, vec![v, serde_json::json!([])]).remove(0);
        let dash = serde_json::json!([[45], {"ok": [97]}]);
        assert_eq!(given(serde_json::json!("a")), serde_json::json!([dash]));
        assert_eq!(
            given(serde_json::json!({"-": "a", "d": {"err": 21}, "e": {"ok": "b"}})),
            serde_json::json!([dash, [[100], {"err": 21}], [[101], {"ok": [98]}]])
        );
    }
}
