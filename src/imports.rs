//! The local files that an original names: what it imports, includes or shares a Go package with, and what
//! those name in turn. It reads the source and runs nothing, so it misses imports made at run time, data files,
//! and other packages. The lock covers such a file only if the user tracks it, so the user has to hear of it.

use crate::{analyze, lacks, package, source};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Enough for a project, and a stop for a generated one.
const MOST: usize = 500;

/// The language of a file that can name others.
pub fn lang_of(path: &Path) -> Option<&'static str> {
    Some(match path.extension()?.to_str()? {
        "py" | "pyi" => "python",
        "js" | "jsx" | "cjs" | "mjs" | "ts" | "tsx" | "cts" | "mts" => "typescript",
        "rs" => "rust",
        "go" => "go",
        "c" | "h" | "inc" | "inl" => "c",
        _ => return None,
    })
}

/// Every local file that `path` needs by its source, without `path` itself.
pub fn local_files(path: &Path) -> BTreeSet<PathBuf> {
    let Ok(start) = path.canonicalize() else {
        return BTreeSet::new();
    };
    let mut found = BTreeSet::from([start.clone()]);
    let mut todo = vec![start.clone()];
    while let Some(file) = todo.pop() {
        let (Some(lang), Ok(text)) = (lang_of(&file), std::fs::read_to_string(&file)) else {
            continue;
        };
        let dir = file.parent().unwrap_or(Path::new("/"));
        let named = match lang {
            "python" => python(dir, &text),
            "typescript" => javascript(dir, &text),
            "rust" => rust(&file, dir, &text),
            "go" => go(&file, dir, &text),
            _ => c(dir, &text),
        };
        for path in named {
            if found.len() < MOST
                && let Ok(path) = path.canonicalize()
                && path.is_file()
                && found.insert(path.clone())
            {
                todo.push(path);
            }
        }
    }
    found.remove(&start);
    found
}

/// `a.b.c` from `base`: the files that importing it runs, and the folder it ends in if it is one.
fn python_module(base: &Path, parts: &[&str], out: &mut Vec<PathBuf>) -> Option<PathBuf> {
    let mut at = base.to_path_buf();
    for part in parts {
        let file = at.join(format!("{part}.py"));
        at.push(part);
        if at.is_dir() && (at.join("__init__.py").is_file() || !file.is_file()) {
            out.extend(python_init(&at));
        } else {
            out.push(file);
            return None;
        }
    }
    Some(at)
}

fn python_init(dir: &Path) -> Option<PathBuf> {
    let file = dir.join("__init__.py");
    // Most are empty, and say nothing.
    std::fs::metadata(&file)
        .is_ok_and(|m| m.len() > 0)
        .then_some(file)
}

fn python(dir: &Path, text: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    // Where the harness has Python look: the file's folder, and the one that holds its package.
    let top = dir
        .ancestors()
        .find(|d| !d.join("__init__.py").is_file())
        .unwrap_or(dir);
    let absolute = |parts: &[&str]| {
        let first = parts.first()?;
        [dir, top]
            .into_iter()
            .find(|d| d.join(format!("{first}.py")).is_file() || d.join(first).is_dir())
    };
    let name = |s: &str| s.split_whitespace().next().unwrap_or("").to_string();
    for line in lacks::python_lines(text).lines() {
        for l in line.split(';').map(str::trim) {
            if let Some(rest) = l.strip_prefix("import ") {
                for item in rest.split(',') {
                    let item = name(item);
                    let parts: Vec<&str> = item.split('.').collect();
                    if let Some(base) = absolute(&parts) {
                        python_module(base, &parts, &mut out);
                    }
                }
            } else if let Some((from, items)) = l
                .strip_prefix("from")
                .filter(|r| r.starts_with([' ', '\t', '.']))
                .and_then(|r| {
                    let at = source::find_word(r, "import", 0)?;
                    Some((&r[..at], &r[at + "import".len()..]))
                })
            {
                let from = from.trim();
                let rest = from.trim_start_matches('.');
                let dots = from.len() - rest.len();
                let parts: Vec<&str> = rest.split('.').filter(|p| !p.is_empty()).collect();
                let base = if dots > 0 {
                    let base = dir.ancestors().nth(dots - 1);
                    out.extend(base.and_then(python_init));
                    base
                } else {
                    absolute(&parts)
                };
                // What it takes from a folder may be a module there.
                if let Some(base) = base
                    && let Some(folder) = python_module(base, &parts, &mut out)
                {
                    for item in items.trim_matches(['(', ')', ' ']).split(',') {
                        let item = name(item);
                        if !item.is_empty() && item != "*" {
                            python_module(&folder, &[&item], &mut out);
                        }
                    }
                }
            }
        }
    }
    out
}

/// Each string of `text`, with the code before it.
fn strings<'a>(code: &'a str, text: &'a str) -> Vec<(&'a str, &'a str)> {
    let b = code.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if !matches!(b[i], b'"' | b'\'' | b'`') {
            i += 1;
            continue;
        }
        // The mask leaves only the quotes.
        let Some(len) = b[i + 1..].iter().position(|c| *c == b[i]) else {
            break;
        };
        if let (Some(before), Some(inside)) = (code.get(..i), text.get(i + 1..i + 1 + len)) {
            out.push((before.trim_end(), inside));
        }
        i += len + 2;
    }
    out
}

fn ends_with_word(code: &str, word: &str) -> bool {
    code.strip_suffix(word)
        .is_some_and(|rest| !rest.ends_with(|c: char| c.is_alphanumeric() || "_$.".contains(c)))
}

fn javascript(dir: &Path, text: &str) -> Vec<PathBuf> {
    const EXTENSIONS: [&str; 9] = ["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs", "json"];
    let code = analyze::mask_c_like(text);
    let mut out = Vec::new();
    for (before, name) in strings(&code, text) {
        let called = before
            .strip_suffix('(')
            .map(str::trim_end)
            .is_some_and(|b| ends_with_word(b, "require") || ends_with_word(b, "import"));
        if !name.starts_with('.')
            || !(called || ends_with_word(before, "from") || ends_with_word(before, "import"))
        {
            continue;
        }
        // `import type` leaves nothing in the program.
        let statement = before.rsplit([';', '\n']).next().unwrap_or("").trim();
        if ["import type ", "export type "]
            .iter()
            .any(|t| statement.starts_with(t))
        {
            continue;
        }
        let path = dir.join(name);
        let with = |p: &Path, ext: &str| {
            let mut s = p.as_os_str().to_os_string();
            s.push(".");
            s.push(ext);
            PathBuf::from(s)
        };
        // TypeScript's `./x.js` can be x.ts.
        let written = path.with_extension("");
        let found = std::iter::once(path.clone())
            .chain(EXTENSIONS.iter().map(|e| with(&path, e)))
            .chain(EXTENSIONS.iter().map(|e| with(&written, e)))
            .chain(
                EXTENSIONS
                    .iter()
                    .map(|e| path.join("index").with_extension(e)),
            )
            .find(|p| p.is_file());
        out.extend(found);
    }
    out
}

fn rust(file: &Path, dir: &Path, text: &str) -> Vec<PathBuf> {
    let code = source::mask(text);
    let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    // The folder of this module's children.
    let own = if matches!(stem, "lib" | "main" | "mod") {
        dir.to_path_buf()
    } else {
        dir.join(stem)
    };
    let module = |dir: &Path, name: &str| {
        [
            dir.join(format!("{name}.rs")),
            dir.join(name).join("mod.rs"),
        ]
        .into_iter()
        .find(|p| p.is_file())
    };
    let ident = |s: &str| -> String {
        s.trim_start()
            .chars()
            .take_while(|c| *c == '_' || c.is_alphanumeric())
            .collect()
    };
    let quoted = |at: usize| text.get(at..)?.split('"').nth(1).map(|name| dir.join(name));
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = source::find_word(&code, "mod", from) {
        from = at + 3;
        let name = ident(&code[from..]);
        if !code[from..].trim_start()[name.len()..]
            .trim_start()
            .starts_with(';')
        {
            continue;
        }
        let before = code[..at].trim_end().trim_end_matches("pub").trim_end();
        match before.rfind("#[path").filter(|_| before.ends_with(']')) {
            Some(p) if !before[p..].contains(';') => out.extend(quoted(p)),
            _ => out.extend(module(&own, &name)),
        }
    }
    for word in ["include", "include_str", "include_bytes"] {
        let mut from = 0;
        while let Some(at) = source::find_word(&code, word, from) {
            from = at + word.len();
            if code[from..].starts_with('!') {
                out.extend(quoted(from));
            }
        }
    }
    // `crate::a::b`, and the same through `super`.
    let root = dir
        .ancestors()
        .find(|d| d.join("lib.rs").is_file() || d.join("main.rs").is_file())
        .unwrap_or(dir);
    let above = own.parent().unwrap_or(dir);
    for (word, base) in [("crate", root), ("super", above)] {
        let mut from = 0;
        while let Some(at) = source::find_word(&code, word, from) {
            from = at + word.len();
            let Some(rest) = code[from..].strip_prefix("::") else {
                continue;
            };
            let heads: Vec<&str> = match rest.strip_prefix('{') {
                Some(group) => group.split('}').next().unwrap_or("").split(',').collect(),
                None => vec![rest],
            };
            for head in heads {
                let (mut dir, mut rest) = (base.to_path_buf(), head);
                loop {
                    let name = ident(rest);
                    let Some(file) = module(&dir, &name).filter(|_| !name.is_empty()) else {
                        break;
                    };
                    out.push(file);
                    dir.push(&name);
                    match rest.trim_start()[name.len()..].strip_prefix("::") {
                        Some(r) => rest = r,
                        None => break,
                    }
                }
            }
        }
    }
    out
}

fn go(file: &Path, dir: &Path, text: &str) -> Vec<PathBuf> {
    // A package is built whole.
    let mut out: Vec<PathBuf> = package::go_siblings(file, text)
        .into_iter()
        .map(|(p, _)| p)
        .collect();
    let Some((root, module)) = dir.ancestors().find_map(|d| {
        let text = std::fs::read_to_string(d.join("go.mod")).ok()?;
        let name = text.lines().find_map(|l| l.strip_prefix("module "))?;
        Some((d, name.trim().trim_matches('"').to_string()))
    }) else {
        return out;
    };
    let code = analyze::mask_c_like(text);
    let imports = code
        .find("\nfunc ")
        .map_or(code.as_str(), |end| &code[..end]);
    for (_, name) in strings(imports, text) {
        let Some(rest) = name.strip_prefix(&module) else {
            continue;
        };
        if !rest.is_empty() && !rest.starts_with('/') {
            continue;
        }
        let folder = root.join(rest.trim_start_matches('/'));
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.ends_with(".go") && !name.ends_with("_test.go") {
                out.push(entry.path());
            }
        }
    }
    out
}

fn c(dir: &Path, text: &str) -> Vec<PathBuf> {
    let code = analyze::mask_c_like(text);
    code.lines()
        .zip(text.lines())
        .filter(|(code, _)| {
            code.trim_start()
                .strip_prefix('#')
                .is_some_and(|l| l.trim_start().starts_with("include"))
        })
        .filter_map(|(_, l)| l.split('"').nth(1))
        .map(|name| dir.join(name))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `start` needs, among files given as path and text.
    fn needs(files: &[(&str, &str)], start: &str) -> Vec<String> {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().canonicalize().unwrap();
        for (name, text) in files {
            let p = root.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        local_files(&root.join(start))
            .iter()
            .map(|p| p.strip_prefix(&root).unwrap().display().to_string())
            .collect()
    }

    #[test]
    fn python() {
        let files = [
            (
                "m.py",
                "import os, helper\nfrom my_import_x import y\n# import notes\n\"\"\"\nimport quoted\n\"\"\"\ndef f():\n    from pkg import (\n        one,\n        two as t,\n    )\n",
            ),
            ("helper.py", "import deep.er as e\n"),
            ("deep/er.py", ""),
            ("notes.py", ""),
            ("my_import_x.py", ""),
            ("quoted.py", ""),
            ("unused.py", ""),
            ("pkg/__init__.py", "A = 1\n"),
            (
                "pkg/one.py",
                "from . import three\nfrom ..helper import x\n",
            ),
            ("pkg/two.py", ""),
            ("pkg/three.py", ""),
            ("os/readme.txt", ""),
        ];
        assert_eq!(
            needs(&files, "m.py"),
            [
                "deep/er.py",
                "helper.py",
                "my_import_x.py",
                "pkg/__init__.py",
                "pkg/one.py",
                "pkg/three.py",
                "pkg/two.py"
            ]
        );
        assert!(needs(&files, "unused.py").is_empty());
        // A cycle ends, and a file isn't its own helper.
        let cycle = [("a.py", "import b\n"), ("b.py", "import a\n")];
        assert_eq!(needs(&cycle, "a.py"), ["b.py"]);
    }

    #[test]
    fn javascript() {
        let files = [
            (
                "src/a.ts",
                "import { b } from \"./b.js\";\nimport type { T } from \"./types\";\n// import x from \"./no\";\nconst c = require('../c');\nexport {\n  d,\n} from './d';\nimport './e.json';\nconst s = \"./no\";\nimport z from \"lodash\";\n",
            ),
            ("src/b.ts", ""),
            ("src/types.ts", ""),
            ("src/no.ts", ""),
            ("c/index.js", "await import(`./more.mjs`)\n"),
            ("c/more.mjs", ""),
            ("src/d.tsx", ""),
            ("src/e.json", "{}"),
        ];
        assert_eq!(
            needs(&files, "src/a.ts"),
            [
                "c/index.js",
                "c/more.mjs",
                "src/b.ts",
                "src/d.tsx",
                "src/e.json"
            ]
        );
    }

    #[test]
    fn rust() {
        let files = [
            (
                "src/a.rs",
                "use crate::{b::f, deep::er::g};\nuse std::fmt;\nmod kid;\nmod here { }\n#[path = \"odd.rs\"]\npub mod other;\nconst T: &str = include_str!(\"t.txt\");\n// mod c;\n",
            ),
            ("src/lib.rs", "mod a;\nmod b;\nmod c;\nmod deep;\n"),
            ("src/b.rs", "use super::c::h;\n"),
            ("src/c.rs", ""),
            ("src/unused.rs", ""),
            ("src/deep/mod.rs", ""),
            ("src/deep/er.rs", ""),
            ("src/a/kid.rs", ""),
            ("src/odd.rs", ""),
            ("src/t.txt", ""),
        ];
        assert_eq!(
            needs(&files, "src/a.rs"),
            [
                "src/a/kid.rs",
                "src/b.rs",
                "src/c.rs",
                "src/deep/er.rs",
                "src/deep/mod.rs",
                "src/odd.rs",
                "src/t.txt"
            ]
        );
    }

    #[test]
    fn go_and_c() {
        let files = [
            ("go.mod", "module example.com/m\n\ngo 1.22\n"),
            (
                "a.go",
                "package m\n\nimport (\n\t\"strings\"\n\t\"example.com/m/in\"\n\t\"example.com/more\"\n)\n\nfunc A() string { return \"example.com/m/no\" }\n",
            ),
            ("b.go", "package m\n"),
            ("b_test.go", "package m\n"),
            ("in/x.go", "package in\n"),
            ("no/x.go", "package no\n"),
        ];
        assert_eq!(needs(&files, "a.go"), ["b.go", "in/x.go"]);
        // Without go.mod, nothing says which imports are its own.
        assert_eq!(needs(&files[1..], "a.go"), ["b.go"]);
        let files = [
            (
                "a.c",
                "#include <stdio.h>\n#include \"a.h\"\n// #include \"no.h\"\n",
            ),
            ("a.h", "# include \"in/b.h\"\n"),
            ("in/b.h", ""),
            ("no.h", ""),
        ];
        assert_eq!(needs(&files, "a.c"), ["a.h", "in/b.h"]);
    }
}
