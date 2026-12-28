//! Originals that are one file of a package: they record as part of it, and its files stay as
//! they were. Tests that need a tool skip themselves when it's missing.

use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Stdio};

fn has(program: &str, flag: &str) -> bool {
    Command::new(program)
        .arg(flag)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Runs the tool in `dir`, and gives its exit status and output.
fn run(dir: &Path, args: &[&str]) -> (Option<i32>, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_rattle-anything"))
        .env("XDG_DATA_HOME", "/nonexistent/data")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    let text = [o.stdout, o.stderr].map(|b| String::from_utf8_lossy(&b).to_string());
    (o.status.code(), text.concat())
}

fn write(dir: &Path, files: &[(&str, &str)]) {
    for (name, text) in files {
        let p = dir.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
}

fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                out.insert(p.display().to_string(), vec![]);
                walk(&p, out);
            } else {
                out.insert(p.display().to_string(), std::fs::read(&p).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, &mut out);
    out
}

/// Bridges `function` of `src/FILE`, records it with `inputs`, and gives the answers. Nothing in
/// `src/` may change.
fn answers(dir: &Path, file: &str, function: &str, more: &[&str], inputs: &[Value]) -> Vec<Value> {
    recorded(dir, file, function, more, inputs).0
}

/// The answers, and what `record` said.
fn recorded(
    dir: &Path,
    file: &str,
    function: &str,
    more: &[&str],
    inputs: &[Value],
) -> (Vec<Value>, String) {
    let before = snapshot(&dir.join("src"));
    let out = format!("port-{}", function.replace('.', "-"));
    let from = format!("src/{file}");
    let mut args = vec!["bridge", &from, function, "--out", &out];
    args.extend(more);
    let (status, text) = run(dir, &args);
    assert_eq!(status, Some(0), "{text}");
    let lines: String = inputs.iter().map(|i| format!("{i}\n")).collect();
    std::fs::write(dir.join("inputs.jsonl"), lines).unwrap();
    let (status, text) = run(
        dir,
        &["record", &out, "--cases", "30", "--inputs", "inputs.jsonl"],
    );
    assert_eq!(status, Some(0), "{text}");
    assert_eq!(
        before,
        snapshot(&dir.join("src")),
        "the original's files changed"
    );
    let cases =
        std::fs::read_to_string(dir.join(&out).join(".rattle-anything/cases.jsonl")).unwrap();
    let cases: Vec<Value> = cases
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let answers = inputs
        .iter()
        .map(|i| {
            let c = cases.iter().find(|c| c["args"] == *i);
            c.unwrap_or_else(|| panic!("{i} wasn't recorded"))["expect"]["ok"].clone()
        })
        .collect();
    (answers, text)
}

#[test]
fn a_python_file_records_in_its_package() {
    if !has("python3", "--version") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    write(
        dir,
        &[
            ("src/pkg/__init__.py", ""),
            ("src/pkg/base.py", "STEP = 2\n"),
            ("src/pkg/sub/__init__.py", ""),
            (
                "src/pkg/sub/m.py",
                "from typing import NewType\nfrom ..base import STEP\nName = NewType(\"Name\", str)\n\n\
                 def step(\n    x: int,\n) -> int:\n    return x + STEP\n\n\
                 def flip(b: bytes) -> bytes:\n    assert isinstance(b, bytes)\n    return b[::-1]\n\n\
                 def cut(s: str, *, keep: int = 1) -> str:\n    return s[:keep]\n\n\
                 def name(s: str) -> Name:\n    return Name(s.lower())\n",
            ),
            // A folder without __init__.py is a package too when a file imports from it.
            ("src/plain/k.py", "K = 5\n"),
            (
                "src/plain/m.py",
                "from .k import K\n\ndef k(x: int) -> int:\n    return x * 0 + K\n",
            ),
            // Its name is taken by a standard module, but it can load alone.
            ("src/json/__init__.py", ""),
            ("src/json/m.py", "def same(x: int) -> int:\n    return x\n"),
            (
                "src/pkg/needs.py",
                "import no_such_module\nfrom .base import STEP\n\ndef f(x: int) -> int:\n    return x\n",
            ),
        ],
    );
    let m = "pkg/sub/m.py";
    assert_eq!(answers(dir, m, "step", &[], &[json!([40])]), [json!(42)]);
    assert_eq!(
        answers(dir, m, "flip", &[], &[json!([[1, 2, 3]])]),
        [json!([3, 2, 1])]
    );
    assert_eq!(answers(dir, m, "name", &[], &[json!(["AbC"])]), ["abc"]);
    assert_eq!(answers(dir, m, "cut", &[], &[json!(["abc", 2])]), ["ab"]);
    assert_eq!(
        answers(dir, "plain/m.py", "k", &[], &[json!([7])]),
        [json!(5)]
    );
    assert_eq!(
        answers(dir, "json/m.py", "same", &[], &[json!([7])]),
        [json!(7)]
    );

    // The original is more than its file: the gate asks it again after another one changes.
    let (_, text) = run(dir, &["gate", "port-step", "--runner", "preview"]);
    assert!(!text.contains("aren't the original's"), "{text}");
    write(dir, &[("src/pkg/base.py", "STEP = 3\n")]);
    let (status, text) = run(dir, &["gate", "port-step", "--runner", "preview"]);
    assert_eq!(status, Some(1), "{text}");
    assert!(
        text.contains("recorded answers aren't the original's"),
        "{text}"
    );

    run(dir, &["bridge", "src/pkg/needs.py", "f", "--out", "needs"]);
    let (status, text) = run(dir, &["record", "needs"]);
    assert_ne!(status, Some(0));
    assert!(text.contains("imports `no_such_module`"), "{text}");
    assert!(!text.contains("Traceback"), "{text}");
}

#[test]
fn a_go_file_records_in_its_package() {
    if !has("go", "version") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let add = "import \"example.com/m/internal/k\"\n\nfunc Add(x int8) int { return int(x) + k.K + extra }\n\n\
               func Flip(p Pt) (y, x int) { return p.Y, p.X }\n";
    let rest = "const extra = 10\n\ntype Pt struct {\n\tX, Y int\n}\n";
    write(
        dir,
        &[
            (
                "src/go.mod",
                "module example.com/m // the module\n\ngo 1.21\n",
            ),
            ("src/internal/k/k.go", "package k\n\nconst K = 3\n"),
            ("src/lib/add.go", &format!("package lib\n\n{add}")),
            ("src/lib/rest.go", &format!("package lib\n\n{rest}")),
            ("src/lib/rest_test.go", "package lib\n\nthis isn't Go\n"),
            // A program's package, with `main` in another file.
            ("src/cmd/add.go", &format!("package main\n\n{add}")),
            (
                "src/cmd/main.go",
                &format!("package main\n\n{rest}\nfunc main() {{ println(Add(1)) }}\n"),
            ),
            // No go.mod covers this one.
            (
                "src2/a.go",
                "package p\n\nfunc Twice(x int8) int { return two * int(x) }\n",
            ),
            ("src2/b.go", "package p\n\nconst two = 2\n"),
        ],
    );
    // A source export can sit below unavailable Git metadata. Building the
    // temporary Go harness must not consult its enclosing repository.
    std::fs::create_dir(dir.join(".git")).unwrap();
    for file in ["lib/add.go", "cmd/add.go"] {
        let inside = dir.join(file.replace('/', "-"));
        std::fs::create_dir(&inside).unwrap();
        let (status, text) = run(
            &inside,
            &["bridge", &format!("../src/{file}"), "--all", "--out", "p"],
        );
        assert_eq!(status, Some(0), "{text}");
        assert!(text.contains("fn flip(p: &Pt) -> (i64, i64)"), "{text}");
        let before = snapshot(&dir.join("src"));
        let (status, text) = run(&inside, &["record", "p", "--cases", "30"]);
        assert_eq!(status, Some(0), "{text}");
        assert_eq!(before, snapshot(&dir.join("src")));
        assert!(text.contains("reach every line"), "{text}");
        let cases = std::fs::read_to_string(inside.join("p/.rattle-anything/cases.jsonl")).unwrap();
        for c in cases
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
        {
            let x = c["args"][0].as_i64().unwrap();
            assert_eq!(c["expect"]["ok"], json!(x + 13), "{c}");
        }
    }
    let (_, text) = run(dir, &["bridge", "src2/a.go", "Twice", "--out", "twice"]);
    let (status, more) = run(dir, &["record", "twice"]);
    assert_eq!(status, Some(0), "{text}{more}");
}

#[test]
fn a_rust_file_records_in_its_crate() {
    if !has("cargo", "--version") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    write(
        dir,
        &[
            (
                "src/Cargo.toml",
                "[workspace]\nmembers = [\"a\", \"b\"]\nresolver = \"2\"\n\n[workspace.package]\nedition = \"2021\"\nversion = \"0.1.0\"\n\n[workspace.dependencies]\nb = { path = \"b\" }\n",
            ),
            (
                "src/a/Cargo.toml",
                "[package]\nname = \"a-crate\"\nedition.workspace = true\nversion.workspace = true\n\n[dependencies]\nb.workspace = true\n\n[features]\ndefault = [\"x\"]\nx = []\n",
            ),
            ("src/a/README.md", "A crate.\n"),
            (
                "src/a/src/lib.rs",
                "#![no_std]\n#![forbid(unsafe_code)]\n#![doc = include_str!(\"../README.md\")]\nextern crate alloc;\nmod deep;\npub use deep::outer;\n",
            ),
            (
                "src/a/src/deep/mod.rs",
                "mod inner;\npub fn outer(x: u8) -> u8 {\n    inner::third(x)\n}\n",
            ),
            (
                "src/a/src/deep/inner.rs",
                "#[cfg(feature = \"x\")]\nuse b::third as t;\n\npub(super) fn third(x: u8) -> u8 {\n    t(x)\n}\n",
            ),
            (
                "src/b/Cargo.toml",
                "[package]\nname = \"b\"\nedition.workspace = true\nversion.workspace = true\n",
            ),
            (
                "src/b/src/lib.rs",
                "pub fn third(x: u8) -> u8 {\n    x / 3\n}\n",
            ),
        ],
    );
    let file = "a/src/deep/inner.rs";
    let (got, text) = recorded(dir, file, "third", &["--level", "safe"], &[json!([99])]);
    assert_eq!(got, [json!(33)]);
    if has("objdump", "--version") {
        assert!(text.contains("reach every line"), "{text}");
    }
    // The copy is public, whatever the original was.
    let port = std::fs::read_to_string(dir.join("port-third/src/lib.rs")).unwrap();
    assert!(port.contains("\npub fn third(x: u8) -> u8 {"), "{port}");
    for args in [
        &["contract", "track", "port-third", "--auto"][..],
        &["contract", "lock", "port-third"],
        &["contract", "check", "port-third"],
    ] {
        let (status, text) = run(dir, args);
        assert_eq!(status, Some(0), "{text}");
        if args[1] == "track" {
            assert!(
                text.contains("src/b/Cargo.toml") && text.contains("src/b/src/lib.rs"),
                "{text}"
            );
        }
    }
    // A change in another crate of the workspace counts: the original is built again.
    write(
        dir,
        &[(
            "src/b/src/lib.rs",
            "pub fn third(x: u8) -> u8 {\n    x / 4\n}\n",
        )],
    );
    let (status, text) = run(dir, &["contract", "check", "port-third"]);
    assert_eq!(status, Some(1), "{text}");
    assert!(
        text.contains("-   dependency: [\"../src/b/src/lib.rs"),
        "{text}"
    );
    let (status, text) = run(dir, &["record", "port-third", "--inputs", "inputs.jsonl"]);
    assert_eq!(status, Some(0), "{text}");
    let cases =
        std::fs::read_to_string(dir.join("port-third/.rattle-anything/cases.jsonl")).unwrap();
    assert!(
        cases.contains(r#""args":[99],"expect":{"ok":24}"#),
        "{cases}"
    );
}

#[test]
fn functions_that_a_js_module_keeps_to_itself_record() {
    if !has("node", "--version") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    write(
        dir,
        &[
            ("src/k.ts", "export const k: number = 3;\n"),
            (
                "src/a.ts",
                "import { k } from \"./k.ts\";\ntype Sign = 1 | 0 | -1;\ntype Px = `${number}px`;\n\
                 function sign(x: number): Sign {\n  return x > k ? 1 : x < k ? -1 : 0;\n}\n\
                 function px(x: number): Px {\n  return `${x}px`;\n}\nexport const used = [sign(1), px(1)];\n",
            ),
            (
                "src/b.mjs",
                "function twice(x) { return x * 2; }\nexport const z = twice(2);\n",
            ),
            (
                "src/c.cjs",
                "const k = 3;\nfunction plus(x) { return x + k; }\nmodule.exports = () => plus(1);\n",
            ),
        ],
    );
    assert_eq!(answers(dir, "a.ts", "sign", &[], &[json!([9])]), [json!(1)]);
    assert_eq!(answers(dir, "a.ts", "px", &[], &[json!([9])]), ["9px"]);
    let sig = ["--sig", "fn twice(x: i32) -> i64"];
    assert_eq!(
        answers(dir, "b.mjs", "twice", &sig, &[json!([9])]),
        [json!(18)]
    );
    let sig = ["--sig", "fn plus(x: i32) -> i64"];
    assert_eq!(
        answers(dir, "c.cjs", "plus", &sig, &[json!([9])]),
        [json!(12)]
    );
}

#[test]
fn c_types_behind_typedefs_and_macros_are_read() {
    if !has("cc", "--version") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    write(
        dir,
        &[
            (
                "src/lib.h",
                "typedef unsigned char Byte;\ntypedef Byte Bytef;\ntypedef unsigned int uInt;\n#define API(t) __attribute__((visibility(\"default\"))) t\n#define local static\nint elsewhere(int);\n",
            ),
            (
                "src/sum.c",
                "#include \"lib.h\"\nAPI(uInt) sum(const Bytef *p, uInt n) {\n  uInt s = 0;\n  while (n--) s += *p++;\n  return s;\n}\n\
                 local uInt half(uInt x) { return x / 2; }\nint calls(int x) { return elsewhere(x); }\n",
            ),
        ],
    );
    assert_eq!(
        answers(dir, "sum.c", "sum", &[], &[json!([[1, 2, 3]])]),
        [json!(6)]
    );
    assert_eq!(
        answers(dir, "sum.c", "half", &[], &[json!([9])]),
        [json!(4)]
    );
}
