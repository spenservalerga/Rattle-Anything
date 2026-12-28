//! `doctor`: what this machine can do. Each missing piece comes with the command that fixes it.

use crate::check::Report;
use crate::project::Project;
use crate::runners::which;
use serde_json::json;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Item {
    name: &'static str,
    ok: bool,
    detail: String,
    needed_for: &'static str,
}

fn version(program: &str, arg: &str) -> Option<String> {
    let out = Command::new(program).arg(arg).output().ok()?;
    let s =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    s.lines().next().map(|l| l.trim().to_string())
}

pub fn doctor(dir: Option<&Path>) -> Report {
    let mut items = Vec::new();
    let x86_linux = std::env::consts::OS == "linux" && std::env::consts::ARCH == "x86_64";
    items.push(Item {
        name: "x86-64 Linux",
        ok: x86_linux,
        detail: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        needed_for: "Rattle builds (its only target); previews and recording work anywhere",
    });
    let cpuinfo = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    items.push(Item {
        name: "AVX2",
        ok: cpuinfo.contains(" avx2"),
        detail: if cpuinfo.contains(" avx2") {
            "present".into()
        } else {
            "not found in /proc/cpuinfo".into()
        },
        needed_for: "Rattle builds",
    });
    let mem_gib = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|m| {
            m.lines()
                .find(|l| l.starts_with("MemTotal"))
                .map(|l| l.to_string())
        })
        .and_then(|l| {
            l.split_whitespace()
                .nth(1)
                .and_then(|k| k.parse::<u64>().ok())
        })
        .map(|kib| {
            let limit = std::fs::read_to_string("/sys/fs/cgroup/memory.max")
                .ok()
                .and_then(|s| s.trim().parse::<u64>().ok());
            kib.min(limit.map_or(u64::MAX, |bytes| bytes / 1024)) / 1024 / 1024
        });
    items.push(Item {
        name: "memory",
        ok: mem_gib.is_some_and(|g| g >= 15),
        detail: mem_gib
            .map(|g| format!("{g} GiB (16 to build with Rattle, 32 to bootstrap it)"))
            .unwrap_or_else(|| "unknown".into()),
        needed_for: "Rattle builds",
    });
    let bazel = which("bazel");
    items.push(Item {
        name: "bazel",
        ok: bazel.is_some(),
        detail: bazel
            .map(|p| {
                format!(
                    "{} ({})",
                    p.display(),
                    version("bazel", "--version").unwrap_or_default()
                )
            })
            .unwrap_or_else(|| {
                "missing: install Bazelisk as `bazel` (https://bazel.build/install/bazelisk)".into()
            }),
        needed_for: "Rattle builds and proofs",
    });
    let project = dir.and_then(|d| Project::load(d).ok());
    let home: Option<PathBuf> = project
        .as_ref()
        .and_then(|p| p.rattle_home())
        .or_else(crate::toolchain::rattle_home);
    let home_ok = home
        .as_ref()
        .is_some_and(|h| h.join("rattle").is_dir() && h.join("antt").is_dir());
    items.push(Item {
        name: "RATTLE_HOME",
        ok: home_ok,
        detail: match &home {
            Some(h) if home_ok => h.display().to_string(),
            Some(h) => format!("{} has no rattle/ and antt/ folders", h.display()),
            None => "unset, and no toolchain is installed: `rattle-anything toolchain install`, or git clone https://github.com/anthropics/rattle and export RATTLE_HOME=/path/to/rattle".into(),
        },
        needed_for: "Rattle builds",
    });
    // RATTLE_COMPILER names one directly, for `--runner unproved`.
    let compiler = std::env::var_os("RATTLE_COMPILER")
        .map(PathBuf::from)
        .filter(|c| c.is_file())
        .or_else(|| home.as_ref().map(|h| h.join("rattle/build/rattle")));
    let compiler_ok = compiler.as_ref().is_some_and(|c| c.is_file());
    items.push(Item {
        name: "rattle compiler",
        ok: compiler_ok,
        detail: match (&compiler, compiler_ok) {
            (Some(c), true) => c.display().to_string(),
            (Some(c), false)
                if c.parent()
                    .is_some_and(|b| b.join("stage1/bootstrap").is_file()) =>
            {
                "bootstrapping: its stage-1 compiler is built, which is enough for `--runner unproved`; proofs wait for build/rattle".into()
            }
            (Some(_), false) => "not bootstrapped: `rattle-anything toolchain install` fetches one, or (cd $RATTLE_HOME/antt && rustup target add x86_64-unknown-linux-musl) && (cd $RATTLE_HOME/rattle && ./bootstrap.sh), 4-6 hours on 12 cores".into(),
            (None, _) => "comes with `rattle-anything toolchain install`".into(),
        },
        needed_for: "Rattle builds and proofs (`--runner rattle`), and `--runner unproved`",
    });
    let rustc = which("rustc");
    items.push(Item {
        name: "rustc",
        ok: rustc.is_some(),
        detail: rustc
            .map(|_| version("rustc", "--version").unwrap_or_default())
            .unwrap_or_else(|| "missing: https://rustup.rs".into()),
        needed_for: "previews (`--runner preview`) and Rust originals",
    });
    let py = which("python3").or_else(|| which("python"));
    items.push(Item {
        name: "python3",
        ok: py.is_some(),
        detail: py
            .map(|p| version(&p.display().to_string(), "--version").unwrap_or_default())
            .unwrap_or_else(|| "missing".into()),
        needed_for: "Python originals",
    });
    let node = which("node");
    let node_v = node.as_ref().and_then(|_| version("node", "--version"));
    let node_ts = node_v.as_ref().and_then(|v| {
        let v = v.trim_start_matches('v');
        let mut it = v.split('.');
        let major: u32 = it.next()?.parse().ok()?;
        let minor: u32 = it.next()?.parse().ok()?;
        Some(major > 22 || (major == 22 && minor >= 7))
    });
    items.push(Item {
        name: "node",
        ok: node.is_some(),
        detail: match (&node_v, node_ts) {
            (Some(v), Some(false)) => format!("{v}: TypeScript originals need 22.7 or later"),
            (Some(v), _) => v.clone(),
            (None, _) => "missing".into(),
        },
        needed_for: "JavaScript and TypeScript originals",
    });
    let cc = which("cc")
        .or_else(|| which("gcc"))
        .or_else(|| which("clang"));
    items.push(Item {
        name: "cc",
        ok: cc.is_some(),
        detail: cc
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "missing".into()),
        needed_for: "C originals",
    });
    let go = which("go");
    items.push(Item {
        name: "go",
        ok: go.is_some(),
        detail: go
            .as_ref()
            .and_then(|_| version("go", "version"))
            .unwrap_or_else(|| "missing".into()),
        needed_for: "Go originals",
    });
    if let Some(p) = &project {
        let module = std::fs::read_to_string(p.dir.join("MODULE.bazel")).unwrap_or_default();
        let placeholder = module.contains("/path/to/rattle");
        items.push(Item {
            name: "MODULE.bazel",
            ok: !placeholder,
            detail: if placeholder {
                "points at a placeholder: run `rattle-anything toolchain install` or set RATTLE_HOME, then `rattle-anything bridge --refresh .`".into()
            } else {
                "points at Rattle".into()
            },
            needed_for: "Rattle builds of this unit",
        });
        items.push(Item {
            name: "recording",
            ok: p.cases_path().exists(),
            detail: if p.cases_path().exists() {
                "recorded".into()
            } else {
                "none yet: `rattle-anything record`".into()
            },
            needed_for: "diff, gate and mutate",
        });
    }
    let rattle_ready = items
        .iter()
        .filter(|i| i.needed_for.starts_with("Rattle builds"))
        .all(|i| i.ok);
    let build_ready = x86_linux && home_ok && compiler_ok;
    let preview_ready = items.iter().any(|i| i.name == "rustc" && i.ok);
    let mut text = String::new();
    for i in &items {
        let _ = writeln!(
            text,
            "{}  {:<16} {}",
            if i.ok { " ok " } else { "MISS" },
            i.name,
            i.detail
        );
        if !i.ok {
            let _ = writeln!(text, "      {:<16} needed for {}", "", i.needed_for);
        }
    }
    text.push('\n');
    if rattle_ready {
        text.push_str("Ready for Rattle builds: diff, mutate and gate can check proofs.\n");
    } else if preview_ready {
        text.push_str("Rattle's toolchain isn't ready, so proofs can't be checked here. You can still bridge, record, lint, and run `diff --runner preview`; the gate will say that proofs are unchecked.\n");
    } else {
        text.push_str("Neither Rattle nor rustc is available: install Rust (https://rustup.rs) for previews.\n");
    }
    if build_ready {
        text.push_str("Ready to `build` and `run` programs written in Rattle, without proofs.\n");
    }
    Report {
        ok: preview_ready,
        json: json!({
            "rattle_ready": rattle_ready,
            "build_ready": build_ready,
            "preview_ready": preview_ready,
            "items": items.iter().map(|i| json!({"name": i.name, "ok": i.ok, "detail": i.detail, "needed_for": i.needed_for})).collect::<Vec<_>>(),
        }),
        text,
    }
}
