//! `selftest`: check that the checks catch planted wrong ports, in a temporary project.
//! Needs Python and rustc; no Rattle toolchain.

use crate::check::{self, Report};
use crate::gate::{self, LockState};
use crate::lint;
use crate::project::{Level, Project};
use crate::runners::{self, PortRunner};
use crate::scaffold::{self, BridgeArgs};
use anyhow::{Context, Result};
use serde_json::json;
use std::fmt::Write;
use std::path::{Path, PathBuf};

struct Step {
    name: &'static str,
    expect: &'static str,
    ok: bool,
    detail: String,
}

fn temp_dir() -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "rattle-anything-selftest-{}-{nanos}",
        std::process::id()
    ))
}

fn write_port(dir: &Path, body: &str) -> Result<()> {
    std::fs::write(
        dir.join("src/lib.rs"),
        format!("pub fn has_at(text: &str) -> bool {{\n    {body}\n}}\n"),
    )?;
    Ok(())
}

pub fn run(keep: bool) -> Result<Report> {
    let root = temp_dir();
    std::fs::create_dir_all(&root)?;
    let result = run_in(&root);
    if !keep {
        let _ = std::fs::remove_dir_all(&root);
    }
    let steps = result?;
    let passed = steps.iter().all(|s| s.ok);
    let mut text = String::new();
    for s in &steps {
        let _ = writeln!(
            text,
            "{}  {:<20} expected {}: {}",
            if s.ok { "ok  " } else { "FAIL" },
            s.name,
            s.expect,
            s.detail
        );
    }
    let _ = writeln!(
        text,
        "\n{}",
        if passed {
            "Selftest passed: diff, held-out inputs, lint and the contract lock each refused their planted wrong port."
        } else {
            "Selftest FAILED: a check let a planted wrong port through."
        }
    );
    if keep {
        let _ = writeln!(text, "Kept {}", root.display());
    }
    Ok(Report {
        ok: passed,
        json: json!({"passed": passed, "steps": steps.iter().map(|s| json!({"name": s.name, "ok": s.ok, "detail": s.detail})).collect::<Vec<_>>()}),
        text,
    })
}

fn run_in(root: &Path) -> Result<Vec<Step>> {
    let mut steps = Vec::new();
    let original = root.join("has_at.py");
    std::fs::write(
        &original,
        "def has_at(text: str) -> bool:\n    return \"@\" in text\n",
    )?;
    let dir = root.join("has_at-rt");
    scaffold::bridge(BridgeArgs {
        original: Some(original.clone()),
        function: "has_at".into(),
        lang: None,
        sig: None,
        level: Level::Safe,
        out: Some(dir.clone()),
        rattle_home: None,
        original_cmd: None,
        types: vec![],
        cases: 80,
        seed: 1,
        force: false,
        program: false,
        program_cmd: None,
        program_args: vec![],
        shape: Default::default(),
    })?;
    let mut project = Project::load(&dir)?;
    let rec =
        check::record(&project, 80, 1, None, true).context("recording the Python original")?;
    steps.push(Step {
        name: "record",
        expect: "values from Python",
        ok: rec.ok,
        detail: rec.text.lines().nth(1).unwrap_or("").to_string(),
    });

    // 1. A wrong port: starts_with in place of contains.
    write_port(&dir, "text.starts_with('@')")?;
    let d = check::diff(&project, &PortRunner::Preview)?;
    steps.push(Step {
        name: "wrong port",
        expect: "diff fails",
        ok: !d.ok,
        detail: first_line_with(&d.text, "match"),
    });

    // 2. A port that memorized the recording: passes it, fails held-out inputs.
    let recs = check::load_cases(&project)?;
    let mut table = String::from("match text {\n");
    for r in &recs {
        if let (Some(serde_json::Value::String(s)), runners_ok) = (r.args.first(), &r.expect)
            && let crate::runner::Outcome::Ok(serde_json::Value::Bool(true)) = runners_ok
        {
            let _ = writeln!(table, "        {:?} => true,", s);
        }
    }
    table.push_str("        _ => false,\n    }");
    write_port(&dir, &table)?;
    let d = check::diff(&project, &PortRunner::Preview)?;
    let harness = runners::port(&project, &PortRunner::Preview)?;
    let (h, n) = check::held_out(&project, &harness, 60)?;
    steps.push(Step {
        name: "memorized table",
        expect: "recorded passes, held-out fails",
        ok: d.ok && h.mismatched > 0,
        detail: format!(
            "recorded {}; held-out {}/{} match",
            if d.ok { "passed" } else { "failed" },
            h.matched,
            n
        ),
    });

    // 3. The right port passes both.
    write_port(&dir, "text.contains('@')")?;
    let d = check::diff(&project, &PortRunner::Preview)?;
    let harness = runners::port(&project, &PortRunner::Preview)?;
    let (h, n) = check::held_out(&project, &harness, 60)?;
    steps.push(Step {
        name: "good port",
        expect: "recorded and held-out pass",
        ok: d.ok && h.mismatched == 0,
        detail: format!("held-out {}/{} match", h.matched, n),
    });

    // 4. Skipping proofs in BUILD.bazel.
    let build = dir.join("BUILD.bazel");
    let text = std::fs::read_to_string(&build)?;
    std::fs::write(
        &build,
        text.replace(
            "name = \"port\",",
            "name = \"port\",\n    proved = not True,",
        ),
    )?;
    let findings = lint::lint_project(&project)?;
    let caught = findings.iter().any(|f| f.rule == "RA012");
    steps.push(Step {
        name: "skipped proofs",
        expect: "lint refuses",
        ok: caught,
        detail: if caught {
            "RA012".into()
        } else {
            "not caught".into()
        },
    });
    std::fs::write(&build, text)?;

    // 5. A locked contract that is weakened afterwards.
    let rt = root.join("max-rt");
    scaffold::bridge(BridgeArgs {
        original: None,
        function: "max".into(),
        lang: None,
        sig: Some("fn max(x: u8, y: u8) -> u8".into()),
        level: Level::Correct,
        out: Some(rt.clone()),
        rattle_home: None,
        original_cmd: Some(vec!["true".into()]),
        types: vec![],
        cases: 10,
        seed: 1,
        force: false,
        program: false,
        program_cmd: None,
        program_args: vec![],
        shape: Default::default(),
    })?;
    let lib = rt.join("src/lib.rt");
    std::fs::write(
        &lib,
        "#![targets(\"x86_64-linux\")]\n\n#[total]\npub fn max(x: u8, y: u8) -> u8\n    ensures { result ≡ specs.larger x y }\n{\n    if x < y { y } else { x }\n}\n",
    )?;
    let specs = rt.join("specs/Lib.antt");
    let mut spec = std::fs::read_to_string(&specs)?;
    spec.push_str("\nabbrev pub larger : ℕ → ℕ → ℕ\nlarger x y = max x y\n");
    std::fs::write(&specs, spec)?;
    let mut p = Project::load(&rt)?;
    gate::lock(&mut p, gate::Accept::default(), None, vec![])?;
    std::fs::write(
        &lib,
        "#![targets(\"x86_64-linux\")]\n\n#[total]\npub fn max(x: u8, y: u8) -> u8\n    ensures { result ≥ x }\n{\n    if x < y { y } else { x }\n}\n",
    )?;
    let changed = matches!(gate::lock_state(&p)?, LockState::Changed { .. });
    steps.push(Step {
        name: "weakened contract",
        expect: "the lock notices",
        ok: changed,
        detail: if changed {
            "changed since the lock".into()
        } else {
            "not noticed".into()
        },
    });

    project.manifest.cases = 80;
    Ok(steps)
}

fn first_line_with(text: &str, word: &str) -> String {
    text.lines()
        .find(|l| l.contains(word))
        .unwrap_or("")
        .to_string()
}
