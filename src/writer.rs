//! A command that writes code or proofs, most likely an AI: `improve --with` and `prove --with` run one.
//!
//! It runs with the user's rights, so nothing here is a sandbox. What it wrote is judged after it stopped, and the
//! files that aren't its to change go back to what they were first.

use crate::lint::files_under;
use anyhow::{Context, Result};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// How a run ended.
pub struct Ran {
    /// The last line that it printed.
    pub said: Option<String>,
    /// None if it was stopped because its time was up.
    pub success: Option<bool>,
}

/// Runs `command` in `dir` with `brief` on stdin.
pub fn run(command: &str, dir: &Path, brief: String, limit: Option<Duration>) -> Result<Ran> {
    let mut child = Command::new("sh")
        .args(["-c", command])
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .with_context(|| format!("starting `{command}`"))?;
    let mut stdin = child.stdin.take().context("the writer's stdin")?;
    // A writer that doesn't read all of it is fine.
    let feeder = std::thread::spawn(move || {
        let _ = stdin.write_all(brief.as_bytes());
    });
    let mut stdout = child.stdout.take().context("the writer's stdout")?;
    let listener = std::thread::spawn(move || {
        let mut said = Vec::new();
        let _ = stdout.read_to_end(&mut said);
        String::from_utf8_lossy(&said).into_owned()
    });
    let start = Instant::now();
    let success = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status.success());
        }
        if limit.is_some_and(|l| start.elapsed() > l) {
            stop(&mut child);
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let _ = feeder.join();
    let said = listener.join().unwrap_or_default();
    let last = said.lines().rev().find(|l| !l.trim().is_empty());
    Ok(Ran {
        said: last.map(|l| l.trim().chars().take(120).collect()),
        success,
    })
}

/// Stops the shell and whatever it started, which would go on writing (and asking an AI) without it.
fn stop(child: &mut Child) {
    let mut all = vec![child.id()];
    let mut i = 0;
    while i < all.len() {
        for pid in children(all[i]) {
            if !all.contains(&pid) {
                all.push(pid);
            }
        }
        i += 1;
    }
    let _ = Command::new("kill")
        .arg("-KILL")
        .args(all.iter().map(u32::to_string))
        .stderr(Stdio::null())
        .status();
    let _ = child.kill();
    let _ = child.wait();
}

/// The processes that this one started, on Linux.
fn children(pid: u32) -> Vec<u32> {
    let Ok(all) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    all.flatten()
        .filter_map(|e| e.file_name().to_str()?.parse().ok())
        .filter(|other: &u32| {
            // `PID (NAME) STATE PARENT ..`, and a name may have anything in it.
            std::fs::read_to_string(format!("/proc/{other}/stat"))
                .ok()
                .and_then(|s| {
                    s.rsplit_once(')')?
                        .1
                        .split_whitespace()
                        .nth(1)?
                        .parse()
                        .ok()
                })
                == Some(pid)
        })
        .collect()
}

/// Every file under the names, with its bytes, by its path from `dir`.
pub fn read_files(dir: &Path, names: &[impl AsRef<Path>]) -> Result<Vec<(PathBuf, Vec<u8>)>> {
    let mut out = Vec::new();
    for name in names {
        for file in files_at(&dir.join(name.as_ref())) {
            let text =
                std::fs::read(&file).with_context(|| format!("reading {}", file.display()))?;
            out.push((file.strip_prefix(dir)?.to_path_buf(), text));
        }
    }
    Ok(out)
}

pub fn files_at(path: &Path) -> Vec<PathBuf> {
    if path.is_file() {
        vec![path.to_path_buf()]
    } else {
        files_under(path)
    }
}

/// Files as they were at some time, to compare with and to go back to.
pub struct Files {
    dir: PathBuf,
    names: Vec<PathBuf>,
    files: Vec<(PathBuf, Vec<u8>)>,
}

impl Files {
    pub fn read(dir: &Path, names: &[impl AsRef<Path>]) -> Result<Files> {
        Ok(Files {
            dir: dir.to_path_buf(),
            names: names.iter().map(|n| n.as_ref().to_path_buf()).collect(),
            files: read_files(dir, names)?,
        })
    }

    /// The files that are new, gone or different now.
    pub fn changed(&self) -> Result<Vec<PathBuf>> {
        let now = read_files(&self.dir, &self.names)?;
        let mut out: Vec<PathBuf> = now
            .iter()
            .filter(|f| !self.files.contains(f))
            .map(|f| f.0.clone())
            .collect();
        out.extend(
            self.files
                .iter()
                .filter(|f| !now.iter().any(|n| n.0 == f.0))
                .map(|f| f.0.clone()),
        );
        Ok(out)
    }

    pub fn put_back(&self) -> Result<()> {
        for path in self.changed()? {
            let to = self.dir.join(&path);
            match self.files.iter().find(|f| f.0 == path) {
                Some((_, text)) => {
                    std::fs::create_dir_all(to.parent().context("a file's folder")?)?;
                    std::fs::write(&to, text)?;
                }
                None => std::fs::remove_file(&to)?,
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_go_back() {
        let tmp = tempfile::tempdir().unwrap();
        let at = |p: &str| tmp.path().join(p);
        std::fs::create_dir_all(at("a/b")).unwrap();
        std::fs::write(at("a/b/x"), "x").unwrap();
        std::fs::write(at("a/y"), "y").unwrap();
        std::fs::write(at("z"), "z").unwrap();
        let was = Files::read(tmp.path(), &["a", "z", "none"]).unwrap();
        assert!(was.changed().unwrap().is_empty());
        std::fs::write(at("a/b/x"), "other").unwrap();
        std::fs::write(at("a/new"), "new").unwrap();
        std::fs::write(at("elsewhere"), "mine").unwrap();
        std::fs::remove_file(at("z")).unwrap();
        assert_eq!(was.changed().unwrap().len(), 3);
        was.put_back().unwrap();
        assert!(was.changed().unwrap().is_empty());
        assert_eq!(std::fs::read_to_string(at("a/b/x")).unwrap(), "x");
        assert!(!at("a/new").exists() && at("elsewhere").exists());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_writer_is_stopped_with_all_it_started() {
        let tmp = tempfile::tempdir().unwrap();
        let start = Instant::now();
        let ran = run(
            "echo first; (sleep 2; touch late) & sleep 30; echo last",
            tmp.path(),
            "a brief that nobody reads".repeat(9999),
            Some(Duration::from_millis(500)),
        )
        .unwrap();
        assert!(ran.success.is_none() && start.elapsed() < Duration::from_secs(2));
        assert_eq!(ran.said.as_deref(), Some("first"));
        std::thread::sleep(Duration::from_millis(2500));
        assert!(!tmp.path().join("late").exists());
        let ran = run("cat", tmp.path(), "one\ntwo\n\n".into(), None).unwrap();
        assert_eq!(ran.said.as_deref(), Some("two"));
        assert_eq!(ran.success, Some(true));
    }
}
