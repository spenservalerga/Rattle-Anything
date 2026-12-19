//! End-to-end tests that drive the binary. Tests that need Python, Node or rustc skip
//! themselves when the tool is missing.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_rattle-anything"))
}

fn has(program: &str) -> bool {
    Command::new(program)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn run(args: &[&str], cwd: &Path) -> Output {
    bin().args(args).current_dir(cwd).output().expect("runs")
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let p = e.path();
        let name = e.file_name();
        if p.is_dir() {
            copy_dir(&p, &to.join(name));
        } else {
            std::fs::copy(&p, to.join(name)).unwrap();
        }
    }
}

#[test]
fn selftest_catches_planted_ports() {
    if !has("python3") || !has("rustc") {
        eprintln!("skipped: needs python3 and rustc");
        return;
    }
    let o = bin().arg("selftest").output().unwrap();
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("Selftest passed"));
}

#[test]
fn example_passes_behavior_but_not_proofs_in_preview() {
    if !has("rustc") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    copy_dir(&repo().join("examples"), &tmp.path().join("examples"));
    let o = run(
        &[
            "--json",
            "gate",
            "examples/ports/larger-rt",
            "--runner",
            "preview",
        ],
        tmp.path(),
    );
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    let steps = v["result"]["steps"].as_array().unwrap();
    for s in steps {
        let expect = if s["name"] == "proofs" {
            "fail"
        } else {
            "pass"
        };
        assert_eq!(s["status"], expect, "{s}");
    }
}

#[test]
fn weakening_the_locked_spec_fails_the_gate() {
    if !has("rustc") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    copy_dir(&repo().join("examples"), &tmp.path().join("examples"));
    let spec = tmp.path().join("examples/ports/larger-rt/specs/Lib.antt");
    let s = std::fs::read_to_string(&spec).unwrap();
    std::fs::write(
        &spec,
        s.replace("larger x y = cond (ltb x y) y x", "larger x y = x"),
    )
    .unwrap();
    let o = run(
        &["contract", "check", "examples/ports/larger-rt"],
        tmp.path(),
    );
    assert!(!o.status.success());
    assert!(
        text(&o).contains("- larger x y = cond (ltb x y) y x"),
        "{}",
        text(&o)
    );
    let o = run(
        &[
            "--json",
            "gate",
            "examples/ports/larger-rt",
            "--runner",
            "preview",
        ],
        tmp.path(),
    );
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    let contract = v["result"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "contract")
        .unwrap()
        .clone();
    assert_eq!(contract["status"], "fail");
}

#[test]
fn rust_original_at_level_zero_is_free() {
    if !has("rustc") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let o = run(
        &[
            "bridge",
            repo()
                .join("examples/originals/larger.rs")
                .to_str()
                .unwrap(),
            "total",
            "--out",
            "t",
        ],
        tmp.path(),
    );
    assert!(o.status.success(), "{}", text(&o));
    assert!(
        std::fs::read_to_string(tmp.path().join("t/src/lib.rs"))
            .unwrap()
            .contains("sum += x;")
    );
    let o = run(&["record", "t", "--cases", "50"], tmp.path());
    assert!(o.status.success(), "{}", text(&o));
    // Overflowing sums panic in the original, and must abort in the port too.
    assert!(text(&o).contains("failed (error or abort)"));
    let o = run(&["diff", "t", "--runner", "preview"], tmp.path());
    assert!(o.status.success(), "{}", text(&o));
    assert!(
        text(&o).contains("50/50 recorded cases match"),
        "{}",
        text(&o)
    );
}

#[test]
fn typescript_original_records() {
    if !has("node") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let o = run(
        &[
            "bridge",
            repo().join("examples/originals/hasAt.ts").to_str().unwrap(),
            "hasAt",
            "--out",
            "t",
        ],
        tmp.path(),
    );
    assert!(o.status.success(), "{}", text(&o));
    let o = run(&["--json", "record", "t", "--cases", "30"], tmp.path());
    assert!(o.status.success(), "{}", text(&o));
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["result"]["tally"]["ok"], 30);
}

#[test]
fn python_failures_are_excluded_at_total() {
    if !has("python3") || !has("rustc") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let o = run(
        &[
            "bridge",
            repo().join("examples/originals/clamp.py").to_str().unwrap(),
            "clamp",
            "--level",
            "total",
            "--out",
            "t",
        ],
        tmp.path(),
    );
    assert!(o.status.success(), "{}", text(&o));
    std::fs::write(
        tmp.path().join("t/src/lib.rt"),
        "#![targets(\"x86_64-linux\")]\n\n#[total]\npub fn clamp(x: i64, lo: i64, hi: i64) -> i64\n    requires { lo ≤ℤ hi }\n{\n    if x < lo { lo } else if x > hi { hi } else { x }\n}\n",
    )
    .unwrap();
    assert!(
        run(&["record", "t", "--cases", "80"], tmp.path())
            .status
            .success()
    );
    let o = run(&["--json", "diff", "t", "--runner", "preview"], tmp.path());
    assert!(o.status.success(), "{}", text(&o));
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["result"]["mismatched"], 0);
    assert!(v["result"]["excluded"].as_u64().unwrap() > 0);
    // A port at L2 that panics where the original raised is a mismatch, not a match.
    std::fs::write(
        tmp.path().join("t/src/lib.rt"),
        "#![targets(\"x86_64-linux\")]\n\n#[total]\npub fn clamp(x: i64, lo: i64, hi: i64) -> i64\n{\n    if lo > hi { panic!(\"bad\") }\n    if x < lo { lo } else if x > hi { hi } else { x }\n}\n",
    )
    .unwrap();
    let o = run(&["diff", "t", "--runner", "preview"], tmp.path());
    assert!(!o.status.success(), "{}", text(&o));
}

#[test]
fn mcp_lists_tools_without_a_lock_tool() {
    let mut child = bin()
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        use std::io::Write;
        let stdin = child.stdin.as_mut().unwrap();
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{}}}}"#
        )
        .unwrap();
        writeln!(stdin, r#"{{"jsonrpc":"2.0","id":2,"method":"tools/list"}}"#).unwrap();
    }
    drop(child.stdin.take());
    let out = child.wait_with_output().unwrap();
    let lines: Vec<Value> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    let tools: Vec<&str> = lines[1]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(tools.contains(&"gate"));
    assert!(!tools.iter().any(|t| t.contains("lock")));
}

#[test]
fn analyze_ranks_examples() {
    let o = run(&["--json", "analyze", "examples/originals"], &repo());
    assert!(o.status.success());
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    let names: Vec<&str> = v["result"]["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["function"].as_str().unwrap())
        .collect();
    for f in ["clamp", "hasAt", "larger", "total"] {
        assert!(names.contains(&f), "{f} in {names:?}");
    }
}
