//! Storage policy for Bazel. The local mode keeps the workspace action cache.
use crate::{check::Report, runners};
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::{fs, path::Path, process::Command, sync::OnceLock};

#[derive(Clone, Copy, Debug, clap::ValueEnum, PartialEq, Eq)]
pub enum Mode {
    Shared,
    Local,
}

static OPTIONS: OnceLock<(Option<Mode>, bool)> = OnceLock::new();

pub fn configure(mode: Option<Mode>, progress: bool) {
    let _ = OPTIONS.set((mode, progress));
}
pub fn mode() -> Option<Mode> {
    OPTIONS.get().and_then(|o| o.0)
}
pub fn progress() -> bool {
    OPTIONS.get().is_some_and(|o| o.1)
}

fn available(path: &Path) -> Option<u64> {
    let absolute = std::path::absolute(path).ok()?;
    let parent = absolute.ancestors().find(|p| p.is_dir())?;
    let output = Command::new("df")
        .arg("-Pk")
        .arg(parent)
        .env("LC_ALL", "C")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    text.lines()
        .nth(1)?
        .split_whitespace()
        .nth(3)?
        .parse::<u64>()
        .ok()?
        .checked_mul(1024)
}

fn hex(s: &str, n: usize) -> bool {
    s.len() == n
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

// Never recursively delete a cache path from the environment. Only visit Bazel's
// two stores, two-digit shards and matching digest filenames. Ignore symlinks.
fn entries(root: &Path, apply: bool) -> Result<(u64, u64)> {
    let mut count = 0u64;
    let mut bytes = 0u64;
    if !root.try_exists()? {
        return Ok((0, 0));
    }
    ensure!(
        root.symlink_metadata()?.is_dir(),
        "expected a real Bazel cache directory"
    );
    // Validate both before removing anything.
    for store in ["ac", "cas"] {
        let p = root.join(store);
        if p.try_exists()? {
            ensure!(
                p.symlink_metadata()?.is_dir(),
                "refusing a linked cache store"
            );
        }
    }
    for store in ["ac", "cas"] {
        let p = root.join(store);
        if !p.try_exists()? {
            continue;
        }
        ensure!(
            p.symlink_metadata()?.is_dir(),
            "refusing a linked cache store"
        );
        for shard in fs::read_dir(&p)? {
            let shard = shard?;
            let prefix = shard.file_name().to_string_lossy().into_owned();
            if !hex(&prefix, 2) || !shard.file_type()?.is_dir() {
                continue;
            }
            for item in fs::read_dir(shard.path())? {
                let item = item?;
                let name = item.file_name().to_string_lossy().into_owned();
                if !hex(&name, 64) || !name.starts_with(&prefix) || !item.file_type()?.is_file() {
                    continue;
                }
                bytes = bytes
                    .checked_add(item.metadata()?.len())
                    .context("cache size overflow")?;
                count += 1;
                if apply {
                    fs::remove_file(item.path())?;
                }
            }
        }
    }
    Ok((count, bytes))
}

pub fn cache(clean: bool, apply: bool) -> Result<Report> {
    let root = runners::cache_dir()
        .context("no cache directory configured")?
        .join("bazel");
    ensure!(
        root.is_absolute(),
        "cache inspection needs an absolute path"
    );
    let (files, bytes) = entries(&root, apply)?;
    let result = if apply {
        "Removed"
    } else if clean {
        "Would remove"
    } else {
        "Found"
    };
    let hint = if clean && !apply {
        "\nDry run. Stop builds, then repeat with --apply to delete these entries."
    } else {
        ""
    };
    Ok(Report {
        ok: true,
        text: format!(
            "{result} {files} shared Bazel entries ({bytes} bytes) in {}{hint}\n",
            root.display()
        ),
        json: json!({"path":root,"files":files,"bytes":bytes,"removed":apply,"free_bytes":available(&root)}),
    })
}

pub fn inspect(report: &mut Report, ci: bool) {
    let shared = mode() != Some(Mode::Local);
    let mode = if shared { "shared" } else { "local" };
    let cache = runners::cache_dir().map(|p| p.join("bazel"));
    let bazel = std::env::var_os("XDG_CACHE_HOME")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".cache")))
        .map(|p| p.join("bazel"));
    let free = bazel.as_deref().and_then(available);
    let cache_free = cache.as_deref().and_then(available);
    let size = if shared { 16u64 } else { 10u64 };
    let sufficient = free.is_some_and(|x| x >= size << 30)
        && (!shared || cache_free.is_some_and(|x| x >= 7 << 30));
    let display = |x: Option<u64>| {
        x.map(|v| format!("{:.1} GiB", v as f64 / 1073741824.))
            .unwrap_or_else(|| "unknown".into())
    };
    report.text.push_str(&format!("\nCold build estimate ({mode} mode) {size} GiB. Free near Bazel output {}. Shared cache free {}.\n",display(free),display(cache_free)));
    if !sufficient {
        report
            .text
            .push_str("Check free space before a cold build. A warm build may need less.\n");
        if shared {
            report.text.push_str("For one workspace, use bridge --refresh DIR --cache-mode local to avoid a second copy.\n");
        }
    }
    let ready = report.json["rattle_ready"] == true && sufficient;
    report.json["storage"] = json!({"mode":mode,"cold_estimate_gib":size,"output_path":bazel,"output_free_bytes":free,"shared_path":cache,"shared_free_bytes":cache_free,"sufficient":sufficient});
    report.json["ci_ready"] = json!(ready);
    if ci {
        report.text.push_str(if ready {
            "CI preflight passed.\n"
        } else {
            "CI preflight failed. Review toolchain and cold build requirements above.\n"
        });
        report.ok = ready;
    }
}

/// Drain stderr while Bazel runs. Preserve the full log for proof diagnostics
/// and keep stdout reserved for machine-readable results from this CLI.
pub fn run_bazel(dir: &Path, verb: &str, label: &str) -> Result<(bool, String)> {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    let mut cmd = Command::new("bazel");
    cmd.current_dir(dir).args([verb, label]);
    match mode() {
        Some(Mode::Local) => {
            cmd.arg("--disk_cache=");
        }
        Some(Mode::Shared) => {
            let root = runners::cache_dir().context("no shared cache path")?;
            cmd.arg(format!("--disk_cache={}", root.join("bazel").display()));
        }
        None => {}
    }
    let started = std::time::Instant::now();
    let mut out = if progress() {
        eprintln!("[0s] bazel {verb} {label}");
        let mut child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("running bazel")?;
        let mut reader = BufReader::new(child.stderr.take().context("missing bazel stderr")?);
        let drain = std::thread::spawn(move || -> std::io::Result<Vec<u8>> {
            let mut all = vec![];
            loop {
                let start = all.len();
                if reader.read_until(b'\n', &mut all)? == 0 {
                    break;
                }
                let line = String::from_utf8_lossy(&all[start..]);
                let line = line.trim_end();
                if !line.is_empty() {
                    eprintln!("[{}s] {line}", started.elapsed().as_secs());
                }
            }
            Ok(all)
        });
        let mut out = child.wait_with_output()?;
        out.stderr = drain
            .join()
            .map_err(|_| anyhow::anyhow!("reading Bazel progress failed"))??;
        eprintln!(
            "[{}s] bazel {verb} {label} finished with {}",
            started.elapsed().as_secs(),
            out.status
        );
        out
    } else {
        cmd.output().context("running bazel")?
    };
    out.stdout.extend_from_slice(&out.stderr);
    let mut log = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() {
        if log.contains("No space left on device") || log.contains("ENOSPC") {
            log.push_str("\nStorage exhausted. Run doctor --ci and cache status. Use bridge --refresh DIR --cache-mode local for a single workspace. Retry the failed build after freeing space.\n");
        } else if log.contains("OutOfMemoryError") || log.contains("Cannot allocate memory") {
            log.push_str("\nInsufficient memory. Check the runner's memory limit with doctor --ci before retrying.\n");
        }
    }
    Ok((out.status.success(), log))
}
