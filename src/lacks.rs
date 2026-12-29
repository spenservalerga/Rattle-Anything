//! What an original uses that Rattle has nothing for, said before anyone starts a port.
//!
//! `analyze` and `bridge` look at a function and at those of the same file that it calls. This reads the text, so
//! it can miss what is hidden behind a name, and says nothing of a type's methods. `tests/writing.sh` has Rattle's
//! compiler refuse what the table says of Rust.

use crate::source;
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Lack {
    pub what: String,
    /// What to do in the port.
    pub instead: String,
    /// The line of the file that uses it.
    pub line: usize,
    /// The function that uses it, if it isn't the one that was asked about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub through: Option<String>,
}

/// A function of the file.
pub struct Piece<'a> {
    pub name: &'a str,
    /// The line that its body starts on, or its header.
    pub line: usize,
    pub body: &'a str,
}

const REGEX: (&str, &str) = (
    "regular expressions",
    "Rattle's library has none: write the matching as a loop over the bytes",
);
const RANDOM: (&str, &str) = (
    "random numbers",
    "let the caller pass the numbers in, or a seed for a generator that you port. Answers that change can't be recorded",
);
const JSON: (&str, &str) = (
    "a JSON library",
    "write the reader or printer for the one format, or port the part before it",
);
const CLOCK: (&str, &str) = (
    "dates and the clock",
    "let the caller pass the time in as a number. Rattle has `SystemTime` and no calendar",
);
const CRYPTO: (&str, &str) = (
    "a library for hashes or encryption",
    "Rattle has none: port the algorithm too, or leave this part out",
);
const PROCESS: (&str, &str) = (
    "starting other programs",
    "a Rattle program can't: leave that to the caller",
);
const EVAL: (&str, &str) = (
    "code made as it runs",
    "nothing does that in Rattle: write out the cases",
);
const FOREIGN: (&str, &str) = (
    "calls into C or the system",
    "Rattle takes a foreign function's contract without proof: port what it does, or leave it to the caller",
);
const BIG: (&str, &str) = (
    "numbers of any size",
    "Rattle's end at 128 bits: say with a `requires` how large they get, or keep the digits in a list",
);
const WEB: (&str, &str) = (
    "HTTP",
    "Rattle has TCP sockets and no HTTP or TLS: leave the request to the caller",
);
const PACKED: (&str, &str) = (
    "a library for compressed or structured files",
    "Rattle has none: port the format too, or leave this part to the caller",
);
const ASYNC: (&str, &str) = (
    "waiting for other work (`async`)",
    "port the part that computes, as a function that waits for nothing",
);
const VECTORS: (&str, &str) = (
    "a processor's own instructions",
    "`std::simd`, or a plain loop first",
);

/// Words in the code: the languages, what to look for, and what it means. A pattern matches where no longer
/// name starts or ends.
type Row = (
    &'static [&'static str],
    &'static [&'static str],
    (&'static str, &'static str),
);

const TABLE: &[Row] = &[
    (&["python"], &["eval(", "exec(", "compile("], EVAL),
    (&["python"], &["await"], ASYNC),
    (
        &["python"],
        &["yield"],
        (
            "a generator (`yield`)",
            "return the whole list, or write a struct with an `Iterator`",
        ),
    ),
    (
        &["python"],
        &["math.factorial(", "math.comb(", "math.perm("],
        BIG,
    ),
    (&["javascript", "typescript"], &["RegExp("], REGEX),
    (&["javascript", "typescript"], &["await", "Promise"], ASYNC),
    (&["javascript", "typescript"], &["Math.random("], RANDOM),
    (&["javascript", "typescript"], &["JSON."], JSON),
    (
        &["javascript", "typescript"],
        &["new Date", "Date.", "performance."],
        CLOCK,
    ),
    (&["javascript", "typescript"], &["crypto."], CRYPTO),
    (
        &["javascript", "typescript"],
        &["eval(", "new Function("],
        EVAL,
    ),
    (&["javascript", "typescript"], &["BigInt", "bigint"], BIG),
    (
        &["javascript", "typescript"],
        &["fetch(", "XMLHttpRequest"],
        WEB,
    ),
    (
        &["javascript", "typescript"],
        &["document.", "window.", "localStorage"],
        (
            "a browser's page",
            "port what is computed, and leave the page to the caller",
        ),
    ),
    (
        &["javascript", "typescript"],
        &[
            "Intl.",
            "localeCompare(",
            "toLocaleString(",
            "toLocaleUpperCase(",
            "toLocaleLowerCase(",
        ],
        (
            "a language's own rules for text and numbers",
            "Rattle has Unicode's cases and no locales: say which rules the port follows",
        ),
    ),
    (
        &["javascript", "typescript"],
        &["new Proxy(", "Reflect."],
        ("objects that change as it runs", "write out the types"),
    ),
    (
        &["javascript", "typescript"],
        &["function*", "yield"],
        (
            "a generator (`yield`)",
            "return the whole list, or write a struct with an `Iterator`",
        ),
    ),
    (
        &["go"],
        &["go func", "chan", "select {"],
        (
            "goroutines and channels",
            "port the part that computes. Rattle has threads and `mpsc`, and few contracts for them",
        ),
    ),
    (
        &["go"],
        &["recover("],
        (
            "going on after a panic (`recover`)",
            "a panic ends a Rattle program: return an `Option` or a `Result`",
        ),
    ),
    (
        &["rust"],
        &["catch_unwind("],
        (
            "going on after a panic (`catch_unwind`)",
            "a panic ends a Rattle program: return an `Option` or a `Result`",
        ),
    ),
    (
        &["rust"],
        &[
            "asm!(",
            "global_asm!(",
            "core::arch::",
            "std::arch::",
            "_mm_*",
            "_mm256_*",
        ],
        VECTORS,
    ),
    (
        &["rust"],
        &["include_bytes!("],
        ("`include_bytes!`", "`include_str!` for text, or an array"),
    ),
    (&["rust"], &["process::Command::"], PROCESS),
    (&["rust"], &["libc::"], FOREIGN),
    (
        &["rust"],
        &["read_volatile(", "write_volatile("],
        ("volatile reads and writes", "Rattle has none"),
    ),
    (
        &["c"],
        &["asm", "__asm__", "__asm", "_mm_*", "_mm256_*", "_mm512_*"],
        VECTORS,
    ),
    (
        &["c"],
        &["setjmp(", "longjmp("],
        ("jumps out of a function (`setjmp`)", "return a `Result`"),
    ),
    (
        &["c"],
        &["goto"],
        (
            "`goto`",
            "a loop with a label, or a function that returns early",
        ),
    ),
    (
        &["c"],
        &[
            "fork(", "system(", "popen(", "execv(", "execvp(", "execl(", "execve(",
        ],
        PROCESS,
    ),
    (&["c"], &["dlopen(", "syscall(", "mmap(", "ioctl("], FOREIGN),
    (&["c"], &["rand(", "random(", "rand_r("], RANDOM),
    (
        &["c"],
        &["time(", "localtime(", "gmtime(", "strftime(", "mktime("],
        CLOCK,
    ),
    (&["c"], &["regcomp(", "regexec("], REGEX),
    (
        &["c"],
        &["va_start(", "va_arg("],
        (
            "a list of arguments of any length (`va_list`)",
            "take a slice",
        ),
    ),
    (
        &["c"],
        &["union"],
        (
            "a `union`",
            "an `enum`, or `to_le_bytes` and `from_le_bytes`",
        ),
    ),
    (
        &["c"],
        &["long double", "_Complex"],
        (
            "`long double`",
            "`f64`, whose answers differ in the last digits",
        ),
    ),
];

/// Modules that come with the language and that Rattle has nothing like. The others are left to the port.
const MODULES: &[Row] = &[
    (&["python"], &["re"], REGEX),
    (&["python"], &["json"], JSON),
    (&["python"], &["random", "secrets", "uuid"], RANDOM),
    (
        &["python"],
        &["datetime", "time", "calendar", "zoneinfo"],
        CLOCK,
    ),
    (&["python"], &["hashlib", "hmac", "ssl"], CRYPTO),
    (&["python"], &["subprocess", "multiprocessing"], PROCESS),
    (&["python"], &["ctypes"], FOREIGN),
    (&["python"], &["asyncio"], ASYNC),
    (&["python"], &["decimal", "fractions"], BIG),
    (
        &["python"],
        &["urllib.request", "http.client", "http.server"],
        WEB,
    ),
    (
        &["python"],
        &[
            "zlib",
            "gzip",
            "bz2",
            "lzma",
            "zipfile",
            "tarfile",
            "pickle",
            "sqlite3",
            "csv",
            "xml",
            "configparser",
            "tomllib",
        ],
        PACKED,
    ),
    (&["javascript", "typescript"], &["crypto"], CRYPTO),
    (&["javascript", "typescript"], &["child_process"], PROCESS),
    (&["javascript", "typescript"], &["http", "https"], WEB),
    (&["javascript", "typescript"], &["zlib"], PACKED),
    (&["go"], &["regexp"], REGEX),
    (&["go"], &["encoding/json"], JSON),
    (
        &["go"],
        &["math/rand", "math/rand/v2", "crypto/rand"],
        RANDOM,
    ),
    (&["go"], &["time"], CLOCK),
    (&["go"], &["math/big"], BIG),
    (&["go"], &["os/exec"], PROCESS),
    (&["go"], &["net/http"], WEB),
    (&["go"], &["C", "syscall"], FOREIGN),
    (&["go"], &["crypto/*", "hash/*"], CRYPTO),
    (
        &["go"],
        &["reflect"],
        (
            "types looked at as it runs (`reflect`)",
            "write out the types",
        ),
    ),
    (
        &["go"],
        &[
            "compress/*",
            "archive/*",
            "encoding/csv",
            "encoding/xml",
            "encoding/gob",
        ],
        PACKED,
    ),
];

/// The other modules that come with Python and Node. What isn't one of these is a package.
const PYTHON: &str = "abc argparse array ast atexit base64 binascii bisect builtins cmath codecs collections colorsys \
    contextlib copy copyreg ctypes dataclasses difflib dis email enum errno fcntl filecmp fnmatch functools gc getopt getpass \
    gettext glob graphlib heapq html imaplib inspect io ipaddress itertools keyword linecache locale logging mailbox \
    marshal math mimetypes mmap netrc numbers operator os pathlib pdb pkgutil platform plistlib posixpath pprint \
    profile pwd queue quopri readline reprlib resource sched select selectors shelve shlex shutil signal site \
    smtplib socket socketserver stat statistics string stringprep struct symtable sys sysconfig syslog tempfile \
    termios test textwrap threading timeit tkinter token tokenize trace traceback tracemalloc tty turtle types \
    typing unicodedata unittest warnings wave weakref webbrowser wsgiref xmlrpc zipapp zipimport __future__ winreg winsound msvcrt nt";
const NODE: &str = "assert buffer console dgram dns events fs module net os path perf_hooks process punycode \
    querystring readline stream string_decoder test timers tty url util v8 vm worker_threads";

/// A name that the code uses for a module, and what that means.
struct Import {
    /// `re.`, or `compile` after `from re import compile`.
    uses: String,
    what: String,
    instead: String,
}

/// What a file has in it, ready to look at its functions.
pub struct File<'a> {
    lang: &'a str,
    imports: Vec<Import>,
    pieces: Vec<Piece<'a>>,
    /// The code of each piece, without its texts and comments.
    masked: Vec<String>,
}

impl<'a> File<'a> {
    pub fn new(lang: &'a str, path: &Path, text: &str, pieces: Vec<Piece<'a>>) -> File<'a> {
        let masked = pieces.iter().map(|p| mask(lang, p.body)).collect();
        File {
            lang,
            imports: imports(lang, path, text),
            pieces,
            masked,
        }
    }

    /// What the function on that line needs, by itself and through the file's functions that it calls.
    pub fn of(&self, name: &str, line: usize) -> Vec<Lack> {
        let Some(first) = self
            .pieces
            .iter()
            .position(|p| p.name == name && p.line == line)
        else {
            return vec![];
        };
        let mut out: Vec<Lack> = Vec::new();
        let mut seen = HashSet::from([first]);
        let mut next = vec![first];
        while let Some(i) = next.pop() {
            let piece = &self.pieces[i];
            for (at, what, instead) in self.used(i) {
                if out.iter().any(|l| l.what == what) {
                    continue;
                }
                out.push(Lack {
                    what,
                    instead,
                    line: piece.line + piece.body[..at].matches('\n').count(),
                    through: (i != first).then(|| piece.name.to_string()),
                });
            }
            for (j, other) in self.pieces.iter().enumerate() {
                if !seen.contains(&j) && calls(&self.masked[i], other.name) {
                    seen.insert(j);
                    next.push(j);
                }
            }
        }
        out
    }

    /// Where a piece uses what Rattle lacks.
    fn used(&self, i: usize) -> Vec<(usize, String, String)> {
        let code = &self.masked[i];
        let mut out = Vec::new();
        for (langs, patterns, (what, instead)) in TABLE {
            if langs.contains(&self.lang)
                && let Some(at) = patterns.iter().filter_map(|p| find(code, p)).min()
            {
                out.push((at, what.to_string(), instead.to_string()));
            }
        }
        if matches!(self.lang, "javascript" | "typescript")
            && let Some(at) = regex_literal(code)
        {
            out.push((at, REGEX.0.into(), REGEX.1.into()));
        }
        for m in &self.imports {
            if let Some(at) = find(code, &m.uses) {
                out.push((at, m.what.clone(), m.instead.clone()));
            }
        }
        out.sort();
        let mut names = HashSet::new();
        out.retain(|(_, what, _)| names.insert(what.clone()));
        out
    }
}

/// Where a pattern is, as whole words. `*` at its end stands for the rest of a name.
fn find(code: &str, pattern: &str) -> Option<usize> {
    let (word, open) = match pattern.strip_suffix('*') {
        Some(p) => (p, true),
        None => (pattern, false),
    };
    let b = code.as_bytes();
    let name = |c: u8| c == b'_' || c.is_ascii_alphanumeric();
    let ends = open || !word.bytes().last().is_some_and(name);
    let mut from = 0;
    while let Some(off) = code[from..].find(word) {
        let at = from + off;
        let before = at.checked_sub(1).map(|i| b[i]);
        let after = b.get(at + word.len()).copied();
        // `a.time(` isn't `time(`, and `libc::time(` is.
        if !before.is_some_and(|c| name(c) || c == b'.') && (ends || !after.is_some_and(name)) {
            return Some(at);
        }
        from = at + word.len();
    }
    None
}

/// Whether the code calls a function of its own file. `Regex::new(` isn't a call of the file's `new`.
fn calls(code: &str, name: &str) -> bool {
    let call = format!("{name}(");
    let mut from = 0;
    while let Some(off) = find(&code[from..], &call) {
        let at = from + off;
        let before = &code[..at];
        if !before.ends_with("::")
            || ["Self::", "self::", "crate::", "super::"]
                .iter()
                .any(|p| before.ends_with(p))
        {
            return true;
        }
        from = at + call.len();
    }
    false
}

/// `/../` where a value can start, and not a division.
fn regex_literal(code: &str) -> Option<usize> {
    let mut last = b'(';
    let b = code.as_bytes();
    for (i, c) in b.iter().enumerate() {
        if *c == b'/'
            && matches!(last, b'(' | b',' | b'=' | b':' | b'[' | b'!' | b'&' | b'|' | b'?' | b'{' | b';' | b'n')
            && !matches!(b.get(i + 1), None | Some(b'/' | b'*' | b'=' | b' ' | b'\n'))
            // `n` is the end of `return`, or of a name.
            && (last != b'n' || code[..i].trim_end().ends_with("return"))
            && code[i + 1..].split('\n').next().is_some_and(|l| l.contains('/'))
        {
            return Some(i);
        }
        if !c.is_ascii_whitespace() {
            last = *c;
        }
    }
    None
}

/// The code without the insides of its texts and comments, at the same places.
fn mask(lang: &str, text: &str) -> String {
    match lang {
        "rust" => source::mask(text),
        "python" => mask_python(text),
        _ => crate::analyze::mask_c_like(text),
    }
}

fn mask_python(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = b.to_vec();
    let mut i = 0;
    let hide = |out: &mut Vec<u8>, from: usize, to: usize| {
        for x in out.iter_mut().take(to).skip(from) {
            if *x != b'\n' {
                *x = b' ';
            }
        }
    };
    while i < b.len() {
        match b[i] {
            b'#' => {
                let end = text[i..].find('\n').map_or(b.len(), |e| i + e);
                hide(&mut out, i, end);
                i = end;
            }
            q @ (b'"' | b'\'') => {
                let triple = b[i..].starts_with(&[q; 3]);
                let n = if triple { 3 } else { 1 };
                let mut j = i + n;
                while j < b.len() && !b[j..].starts_with(&vec![q; n]) {
                    if !triple && b[j] == b'\n' {
                        break;
                    }
                    j += if b[j] == b'\\' { 2 } else { 1 };
                }
                let end = j.min(b.len());
                hide(&mut out, i + n, end);
                i = end + n;
            }
            _ => i += 1,
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_string())
}

/// The code without its strings and comments, and with `from x import (a,\n b)` on one line.
pub fn python_lines(text: &str) -> String {
    let mut flat = String::new();
    let mut open = 0i32;
    for c in mask_python(text).chars() {
        match c {
            '(' => open += 1,
            ')' => open -= 1,
            _ => {}
        }
        flat.push(if c == '\n' && open > 0 { ' ' } else { c });
    }
    flat
}

/// What is known of a module, or None if a port can do without a word on it.
fn module(lang: &str, name: &str) -> Option<(String, String)> {
    let known = |row: &&Row| {
        row.0.contains(&lang)
            && row.1.iter().any(|m| match m.strip_suffix('*') {
                Some(start) => name.starts_with(start),
                None => *m == name,
            })
    };
    MODULES
        .iter()
        .find(known)
        .map(|(_, _, (what, instead))| (what.to_string(), instead.to_string()))
}

fn package(name: &str) -> (String, String) {
    (
        format!("the package `{name}`"),
        "Rattle has no packages: port the functions of it that are used, or do that part before the call"
            .to_string(),
    )
}

fn imports(lang: &str, path: &Path, text: &str) -> Vec<Import> {
    let mut out = Vec::new();
    let mut add = |uses: String, (what, instead): (String, String)| {
        out.push(Import {
            uses,
            what,
            instead,
        })
    };
    let dir = path.parent().unwrap_or(Path::new("."));
    let ident = |s: &str| {
        s.chars()
            .take_while(|c| *c == '_' || *c == '$' || c.is_alphanumeric())
            .collect::<String>()
    };
    match lang {
        "python" => {
            let known = |name: &str| -> Option<(String, String)> {
                let top = name.split('.').next().unwrap_or(name);
                if let Some(m) = module(lang, name).or_else(|| module(lang, top)) {
                    return Some(m);
                }
                // The project's own, in this folder or one above.
                let own = dir.ancestors().take(6).any(|d| {
                    d.join(format!("{top}.py")).is_file()
                        || d.join(top).is_dir()
                        || d.file_name().is_some_and(|f| f == top)
                });
                let std = PYTHON.split_whitespace().any(|m| m == top);
                // `_json` and the like are Python's own, in C.
                (!top.is_empty() && !top.starts_with('_') && !own && !std).then(|| package(top))
            };
            let flat = python_lines(text);
            for l in flat.lines().map(str::trim) {
                if let Some(rest) = l.strip_prefix("import ") {
                    for part in rest.split(',') {
                        let (name, called) = match part.split_once(" as ") {
                            Some((n, c)) => (n.trim(), c.trim().to_string()),
                            None => (part.trim(), part.trim().to_string()),
                        };
                        if let Some(m) = known(name) {
                            let top = called.split('.').next().unwrap_or("");
                            add(format!("{top}."), m);
                        }
                    }
                } else if let Some((name, items)) = l
                    .strip_prefix("from ")
                    .and_then(|r| r.split_once(" import "))
                    && let Some(m) = known(name.trim())
                {
                    for item in items.trim_matches(['(', ')', ' ']).split(',') {
                        let called = item.split(" as ").last().unwrap_or(item).trim();
                        if !called.is_empty() && called != "*" {
                            add(called.to_string(), m.clone());
                        }
                    }
                }
            }
        }
        "javascript" | "typescript" => {
            for l in text.lines().map(str::trim) {
                let (names, from) = if let Some(rest) = l.strip_prefix("import ") {
                    match rest.split_once(" from ") {
                        Some(x) if !rest.starts_with("type ") => x,
                        _ => continue,
                    }
                } else if let Some((left, right)) = l.split_once("require(") {
                    let names = left
                        .trim_start_matches("const ")
                        .trim_start_matches("let ")
                        .trim_start_matches("var ");
                    (names.trim_end_matches(['=', ' ']), right)
                } else {
                    continue;
                };
                let quoted = |s: &str| {
                    let s = s.trim_start_matches(['"', '\'', '`']);
                    s.split(['"', '\'', '`']).next().unwrap_or("").to_string()
                };
                let from = quoted(from.trim());
                let name = from.strip_prefix("node:").unwrap_or(&from);
                if name.starts_with(['.', '/', '#', '@']) && !name.starts_with('@')
                    || name.is_empty()
                {
                    continue;
                }
                let top = name.split('/').next().unwrap_or(name);
                let found = module(lang, top).or_else(|| {
                    let std = NODE.split_whitespace().any(|m| m == top);
                    (!std).then(|| package(name))
                });
                let Some(m) = found else { continue };
                for n in names.split([',', '{', '}']) {
                    let called = n.split([':', ' ']).rfind(|w| !w.is_empty());
                    let called = ident(called.unwrap_or(""));
                    if !called.is_empty() {
                        add(called, m.clone());
                    }
                }
            }
        }
        "go" => {
            let own = dir
                .ancestors()
                .find_map(|d| std::fs::read_to_string(d.join("go.mod")).ok())
                .and_then(|t| {
                    t.lines()
                        .find_map(|l| l.strip_prefix("module "))
                        .map(|m| m.split_whitespace().next().unwrap_or("").to_string())
                });
            let mut inside = false;
            for l in text.lines().map(str::trim) {
                let spec = if l.starts_with("import (") {
                    inside = true;
                    continue;
                } else if inside && l.starts_with(')') {
                    inside = false;
                    continue;
                } else if let Some(rest) = l.strip_prefix("import ") {
                    rest
                } else if inside {
                    l
                } else {
                    continue;
                };
                let mut parts = spec.split('"');
                let alias = parts.next().unwrap_or("").trim().to_string();
                let Some(name) = parts.next() else { continue };
                let mine = own
                    .as_ref()
                    .is_some_and(|m| name == m || name.starts_with(&format!("{m}/")));
                let first = name.split('/').next().unwrap_or("");
                let found = module(lang, name)
                    .or_else(|| (!mine && first.contains('.')).then(|| package(name)));
                let Some(m) = found else { continue };
                // `gopkg.in/yaml.v3` and `x/v2` are called `yaml` and `x`.
                let mut words = name.rsplit('/');
                let mut last = words.next().unwrap_or(name);
                if last
                    .strip_prefix('v')
                    .is_some_and(|v| v.parse::<u32>().is_ok())
                {
                    last = words.next().unwrap_or(last);
                }
                let called = if alias.is_empty() {
                    last.split(".v").next().unwrap_or(last).to_string()
                } else {
                    alias
                };
                add(format!("{called}."), m);
            }
        }
        "rust" => {
            let code = source::mask(text);
            // This crate and the workspace's, by the names of the folders and files beside it.
            let mut own: HashSet<String> = ["std", "core", "alloc", "crate", "self", "super"]
                .map(String::from)
                .into();
            for d in dir.ancestors().take(4) {
                let Ok(t) = std::fs::read_to_string(d.join("Cargo.toml")) else {
                    continue;
                };
                own.extend(
                    t.lines()
                        .filter_map(|l| l.trim().strip_prefix("name"))
                        .filter_map(|l| l.split('"').nth(1))
                        .map(|n| n.replace('-', "_")),
                );
                own.extend(
                    t.lines()
                        .filter(|l| l.contains("path =") || l.contains("path="))
                        .filter_map(|l| l.split(['=', '.', ' ']).next())
                        .map(|n| n.trim().replace('-', "_")),
                );
            }
            let mut from = 0;
            while let Some(at) = source::find_word(&code, "mod", from) {
                from = at + 3;
                own.insert(ident(code[from..].trim_start()));
            }
            let mut from = 0;
            while let Some(at) = source::find_word(&code, "use", from) {
                from = at + 3;
                let end = code[at..].find(';').map_or(code.len(), |e| at + e);
                let path = code[at + 3..end].trim().trim_start_matches("::");
                let top = ident(path);
                if path.starts_with("std::process::") && find(path, "Command").is_some() {
                    add("Command::".into(), (PROCESS.0.into(), PROCESS.1.into()));
                }
                // `use Shape::*` is an enum's.
                if top.is_empty()
                    || own.contains(&top)
                    || top.starts_with(char::is_uppercase)
                    || !path[top.len()..].starts_with("::")
                {
                    continue;
                }
                for name in path[top.len()..].split(['{', '}', ',']) {
                    let name = name.split(" as ").last().unwrap_or(name).trim();
                    let name = name.rsplit("::").next().unwrap_or(name).trim();
                    if !name.is_empty() && name != "*" && name != "self" {
                        add(name.to_string(), package(&top));
                    }
                }
                add(format!("{top}::"), package(&top));
            }
        }
        _ => {}
    }
    out
}

/// The warning for one or more functions, or None if there is nothing to say.
pub fn text(found: &[(String, Vec<Lack>)]) -> Option<String> {
    let mut by: BTreeMap<(&str, &str), Vec<String>> = BTreeMap::new();
    for (function, lacks) in found {
        for l in lacks {
            let whose = match &l.through {
                Some(t) => format!("`{function}` through `{t}`, line {}", l.line),
                None => format!("`{function}`, line {}", l.line),
            };
            let all = by.entry((&l.what, &l.instead)).or_default();
            if !all.contains(&whose) {
                all.push(whose);
            }
        }
    }
    if by.is_empty() {
        return None;
    }
    let mut rows: Vec<_> = by.into_iter().collect();
    rows.sort_by_key(|(_, whose)| std::cmp::Reverse(whose.len()));
    let mut text = String::new();
    for ((what, instead), whose) in rows {
        const MOST: usize = 3;
        let more = whose.len().saturating_sub(MOST);
        let _ = writeln!(
            text,
            "- **{what}** ({}{}): {instead}.",
            whose[..whose.len().min(MOST)].join("; "),
            if more > 0 {
                format!("; and {more} more")
            } else {
                String::new()
            }
        );
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lacks(lang: &str, text: &str, function: &str) -> Vec<(String, usize, Option<String>)> {
        crate::analyze::lacks_of(lang, Path::new("/nowhere/a"), text, Some(function))
            .into_iter()
            .flat_map(|(_, l)| l)
            .map(|l| (l.what, l.line, l.through))
            .collect()
    }

    fn whats(lang: &str, text: &str, function: &str) -> Vec<String> {
        lacks(lang, text, function)
            .into_iter()
            .map(|l| l.0)
            .collect()
    }

    #[test]
    fn python() {
        let src = "import re, math\nimport numpy as np\nfrom json import dumps as out\nfrom os.path import join\n\n\
                   WORD = 1\n\ndef slug(s: str) -> str:\n    \"\"\"Uses re.sub.\"\"\"\n    return clean(s)\n\n\
                   def clean(s):\n    # np.sum\n    return re.sub('a', 'json', s)\n\n\
                   def plain(x: int) -> int:\n    tree = math.floor(x)\n    return tree.re\n\n\
                   def many(x):\n    a = np.sum(x)\n    return out(a)\n";
        let regex = "regular expressions".to_string();
        assert_eq!(
            lacks("python", src, "slug"),
            [(regex, 14, Some("clean".to_string()))]
        );
        assert!(whats("python", src, "plain").is_empty());
        assert_eq!(
            whats("python", src, "many"),
            ["the package `numpy`", "a JSON library"]
        );
    }

    #[test]
    fn javascript() {
        let src = "import _ from \"lodash\";\nimport { createHash as h } from \"node:crypto\";\nimport { a } from \"./a.js\";\n\
                   export function one(s) {\n  return s.replace(/[a-z]+/g, \"\");\n}\n\
                   function half(n) {\n  return a(n) / 2 / 3; // new Date\n}\n\
                   function both(s) {\n  return _.trim(s) + h(\"md5\");\n}\n";
        assert_eq!(whats("typescript", src, "one"), ["regular expressions"]);
        assert!(whats("typescript", src, "half").is_empty());
        assert_eq!(
            whats("typescript", src, "both"),
            ["the package `lodash`", "a library for hashes or encryption"]
        );
    }

    #[test]
    fn go_rust_and_c() {
        let go = "package p\n\nimport (\n\t\"math/rand\"\n\t\"strings\"\n\ty \"gopkg.in/yaml.v3\"\n)\n\n\
                  func Roll() int {\n\treturn rand.Intn(6)\n}\n\nfunc Up(s string) string {\n\treturn strings.ToUpper(s)\n}\n\n\
                  func Load(b []byte) {\n\ty.Unmarshal(b, nil)\n\tgo func() {}()\n}\n";
        assert_eq!(whats("go", go, "Roll"), ["random numbers"]);
        assert!(whats("go", go, "Up").is_empty());
        assert_eq!(
            whats("go", go, "Load"),
            ["the package `gopkg.in/yaml.v3`", "goroutines and channels"]
        );
        let rust = "use std::collections::HashMap;\nuse regex::Regex;\nuse Kind::*;\nmod other;\nuse other::x;\n\n\
                    pub fn a(s: &str) -> bool {\n    Regex::new(s).is_ok()\n}\n\npub fn b(m: &HashMap<u8, u8>) -> usize {\n    x(m.len())\n}\n";
        assert_eq!(whats("rust", rust, "a"), ["the package `regex`"]);
        assert!(whats("rust", rust, "b").is_empty());
        let c =
            "int f(int n) {\n    if (n) goto out;\n    n = my_rand();\nout:\n    return n;\n}\n";
        assert_eq!(whats("c", c, "f"), ["`goto`"]);
    }
}
