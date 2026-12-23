//! `toolchain`: install Rattle's source and a compiler already built from it, so that checking
//! proofs doesn't start with hours of bootstrapping.
//!
//! What it trusts is fixed in `toolchain/rattle.lock`, which is built into this program: the
//! commit of the source, which Git checks, and the SHA-256 of the compiler. Where the compiler
//! was downloaded from doesn't matter. Proofs are still checked on this machine, by Rattle.

use crate::check::Report;
use anyhow::{Context, Result, bail};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const LOCK: &str = include_str!("../toolchain/rattle.lock");
const SOURCE: &str = "https://github.com/anthropics/rattle";
const RELEASES: &str = "https://github.com/spenservalerga/Rattle-Anything/releases/download";

/// The version of Rattle to install.
struct Pin {
    commit: String,
    sha256: String,
    source: String,
}

impl Pin {
    fn locked() -> Pin {
        let value = |key: &str| {
            LOCK.lines()
                .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
                .expect("toolchain/rattle.lock has a commit and a sha256")
                .trim()
                .to_string()
        };
        Pin {
            commit: value("commit"),
            sha256: value("sha256"),
            source: SOURCE.into(),
        }
    }

    fn short(&self) -> &str {
        &self.commit[..12]
    }

    /// The name of the archive that toolchain/build.sh makes, and of the folder in it.
    fn name(&self) -> String {
        format!("rattle-{}-x86_64-linux", self.short())
    }

    fn url(&self) -> String {
        format!(
            "{RELEASES}/toolchain-{}/{}.tar.xz",
            self.short(),
            self.name()
        )
    }
}

/// Where toolchains go: a folder for each version of Rattle.
fn root() -> Option<PathBuf> {
    let set = |name| std::env::var_os(name).filter(|v| !v.is_empty());
    set("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| set("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .map(|d| d.join("rattle-anything/toolchain"))
}

fn compiler(home: &Path) -> PathBuf {
    home.join("rattle/build/rattle")
}

/// The folder of Rattle's repository: `RATTLE_HOME`, or else the installed toolchain.
pub fn rattle_home() -> Option<PathBuf> {
    std::env::var_os("RATTLE_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            let home = root()?.join(Pin::locked().short());
            compiler(&home).is_file().then_some(home)
        })
}

pub fn install(from: Option<&str>, dry_run: bool) -> Result<Report> {
    let root = root().context("neither XDG_DATA_HOME nor HOME says where to install")?;
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        bail!("Rattle's compiler runs only on x86-64 Linux; previews and recording work here");
    }
    let mut report = install_at(&root, &Pin::locked(), from, dry_run)?;
    if let Some(home) = std::env::var_os("RATTLE_HOME") {
        let _ = writeln!(
            report.text,
            "RATTLE_HOME is set, so {} is used in its place. Unset it to use this one.",
            Path::new(&home).display()
        );
    }
    Ok(report)
}

pub fn status() -> Result<Report> {
    let root = root().context("neither XDG_DATA_HOME nor HOME says where toolchains are")?;
    let pin = Pin::locked();
    let home = root.join(pin.short());
    if !home.exists() {
        return Ok(Report {
            text: format!(
                "Not installed: `rattle-anything toolchain install` puts Rattle {} in {}\n",
                pin.short(),
                home.display()
            ),
            ok: false,
            json: json!({"installed": false, "dir": home, "commit": pin.commit}),
        });
    }
    let problems = problems(&home, &pin)?;
    let ok = problems.is_empty();
    let mut text = format!("Rattle {} in {}\n", pin.short(), home.display());
    for p in &problems {
        let _ = writeln!(text, "  {p}");
    }
    text.push_str(if ok {
        "The source and the compiler are the expected ones.\n"
    } else {
        "Delete that folder, then run `rattle-anything toolchain install`.\n"
    });
    Ok(Report {
        text,
        ok,
        json: json!({"installed": true, "dir": home, "commit": pin.commit, "problems": problems}),
    })
}

/// The folder alone, for scripts: `$(rattle-anything toolchain path)/rattle/docs`.
pub fn path() -> Result<Report> {
    let home = rattle_home().context(
        "Rattle isn't installed: run `rattle-anything toolchain install`, or set RATTLE_HOME",
    )?;
    if !home.join("rattle").is_dir() {
        bail!("RATTLE_HOME is {}, which has no rattle/", home.display());
    }
    Ok(Report {
        text: format!("{}\n", home.display()),
        ok: true,
        json: json!({"dir": home, "compiler": compiler(&home)}),
    })
}

fn install_at(root: &Path, pin: &Pin, from: Option<&str>, dry_run: bool) -> Result<Report> {
    let home = root.join(pin.short());
    let url = pin.url();
    let from = from.unwrap_or(&url);
    let done = |text: String, action: &str| Report {
        text,
        ok: true,
        json: json!({"action": action, "dir": home, "commit": pin.commit, "sha256": pin.sha256}),
    };
    if home.exists() {
        let problems = problems(&home, pin)?;
        if !problems.is_empty() {
            bail!(
                "{} isn't what was installed:\n  {}\nDelete it, then install again",
                home.display(),
                problems.join("\n  ")
            );
        }
        return Ok(done(
            format!(
                "Rattle {} is installed already, in {}\n",
                pin.short(),
                home.display()
            ),
            "present",
        ));
    }
    if dry_run {
        return Ok(done(
            format!(
                "Dry run: nothing is written.\ncompiler  {from}\n          SHA-256 {}\nsource    {} at {}\ninto      {}\n",
                pin.sha256,
                pin.source,
                pin.commit,
                home.display()
            ),
            "dry-run",
        ));
    }

    // Everything is made and checked beside its place, so the folder is whole once it exists.
    let partial = root.join(".partial");
    if partial.exists() {
        std::fs::remove_dir_all(&partial)
            .with_context(|| format!("can't remove {}", partial.display()))?;
    }
    std::fs::create_dir_all(&partial)
        .with_context(|| format!("can't create {}", partial.display()))?;
    let made = (|| {
        let binary = partial.join("compiler");
        fetch_compiler(from, pin, &partial, &binary)?;
        let repository = partial.join("rattle");
        fetch_source(pin, &repository)?;
        let place = compiler(&repository);
        std::fs::create_dir_all(place.parent().unwrap())?;
        std::fs::rename(&binary, &place)?;
        let problems = problems(&repository, pin)?;
        if !problems.is_empty() {
            bail!("the installed files differ: {}", problems.join("; "));
        }
        std::fs::rename(&repository, &home)?;
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&partial);
    made?;
    Ok(done(
        format!(
            "Installed Rattle {} in {}\n\
             The source and the compiler are the expected ones.\n\
             The other commands find it there, with no RATTLE_HOME to set. For a port that was made \
             before, run `rattle-anything bridge --refresh DIR`.\n\
             `rattle-anything doctor` says what else a Rattle build needs, such as Bazel.\n",
            pin.short(),
            home.display()
        ),
        "installed",
    ))
}

/// Puts the compiler from `from` (an archive or the compiler, by URL or path) at `to`, if it is
/// the expected one.
fn fetch_compiler(from: &str, pin: &Pin, work: &Path, to: &Path) -> Result<()> {
    let file = if from.starts_with("https://") {
        eprintln!("Downloading {from}");
        let file = work.join("download");
        run(Command::new("curl")
            .args(["--fail", "--location", "--silent", "--show-error"])
            .args(["--proto", "=https", "--retry", "3", "--output"])
            .arg(&file)
            .arg(from))
        .with_context(|| {
            format!(
                "can't download the compiler. To build it from source instead: {}",
                "https://github.com/spenservalerga/Rattle-Anything/blob/main/docs/verify-with-rattle.md"
            )
        })?;
        file
    } else if from.contains("://") {
        bail!("{from}: only https is allowed");
    } else {
        PathBuf::from(from)
    };
    let mut magic = Vec::new();
    std::io::Read::read_to_end(
        &mut std::io::Read::take(
            std::fs::File::open(&file).with_context(|| format!("can't read {from}"))?,
            6,
        ),
        &mut magic,
    )?;
    if magic == *b"\xfd7zXZ\0" {
        // One member, to standard output: an archive that isn't checked yet writes nothing else.
        run(Command::new("tar")
            .args(["--extract", "--xz", "--to-stdout", "--file"])
            .arg(&file)
            .arg(format!("{}/rattle", pin.name()))
            .stdout(std::fs::File::create(to)?))
        .with_context(|| format!("can't unpack {from}"))?;
    } else {
        std::fs::copy(&file, to)?;
    }
    let got = sha256(to)?;
    if got != pin.sha256 {
        bail!(
            "{from} isn't the expected compiler, so nothing is installed:\n  expected SHA-256 {}\n  got              {got}",
            pin.sha256
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

fn fetch_source(pin: &Pin, to: &Path) -> Result<()> {
    eprintln!(
        "Fetching Rattle's source at {}, about 1 GB on disk",
        pin.short()
    );
    std::fs::create_dir(to)?;
    run(git(to).args(["init", "--quiet"]))?;
    run(git(to)
        .args(["fetch", "--quiet", "--depth", "1", &pin.source])
        .arg(&pin.commit))
    .context("can't fetch Rattle's source")?;
    run(git(to).args(["checkout", "--quiet", "--detach", &pin.commit]))
}

/// What differs from the pinned version in an installed one.
fn problems(home: &Path, pin: &Pin) -> Result<Vec<String>> {
    let mut out = Vec::new();
    // Without a repository of its own, Git would answer for one that is around the folder.
    let head = home
        .join(".git")
        .exists()
        .then(|| output(git(home).args(["rev-parse", "HEAD"])).ok())
        .flatten();
    if head.as_deref().map(str::trim) != Some(&pin.commit) {
        out.push(format!("the source isn't at commit {}", pin.commit));
    } else {
        let changed = output(git(home).args(["status", "--porcelain"]))?;
        let changed: Vec<&str> = changed.lines().collect();
        if let Some(first) = changed.first() {
            out.push(format!(
                "the source has {} changed or added files, such as {}",
                changed.len(),
                first.get(3..).unwrap_or(first)
            ));
        }
    }
    let binary = compiler(home);
    if !binary.is_file() {
        out.push("there is no compiler at rattle/build/rattle".into());
    } else if sha256(&binary)? != pin.sha256 {
        out.push("rattle/build/rattle isn't the expected compiler".into());
    }
    Ok(out)
}

/// Git in `dir`, whatever repository a caller such as a hook was started for.
fn git(dir: &Path) -> Command {
    let mut c = Command::new("git");
    c.arg("-C").arg(dir);
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        c.env_remove(name);
    }
    c
}

fn run(c: &mut Command) -> Result<()> {
    let name = c.get_program().to_string_lossy().to_string();
    let out = c
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .and_then(|child| child.wait_with_output())
        .with_context(|| format!("can't run `{name}`: is it installed?"))?;
    if !out.status.success() {
        bail!(
            "`{name}` failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

fn output(c: &mut Command) -> Result<String> {
    let name = c.get_program().to_string_lossy().to_string();
    let out = c
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("can't run `{name}`: is it installed?"))?;
    if !out.status.success() {
        bail!(
            "`{name}` failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn sha256(path: &Path) -> Result<String> {
    let mut file =
        std::fs::File::open(path).with_context(|| format!("can't read {}", path.display()))?;
    let mut d = Sha256::new();
    std::io::copy(&mut file, &mut d)?;
    Ok(d.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::runners::which;

    /// A stand-in for Rattle's repository, a compiler, and the archive that build.sh makes.
    fn fixture(tmp: &Path) -> Option<(Pin, String, String)> {
        for tool in ["git", "tar", "xz"] {
            which(tool)?;
        }
        let source = tmp.join("source");
        std::fs::create_dir_all(source.join("rattle")).unwrap();
        std::fs::write(source.join("rattle/.gitignore"), "/build/\n").unwrap();
        std::fs::write(source.join("rattle/a.rt"), "a").unwrap();
        run(git(&source).args(["init", "--quiet"])).unwrap();
        run(git(&source).args(["add", "."])).unwrap();
        run(git(&source).args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@localhost",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--quiet",
            "-m",
            "x",
        ]))
        .unwrap();
        let commit = output(git(&source).args(["rev-parse", "HEAD"])).unwrap();
        let binary = tmp.join("rattle");
        std::fs::write(&binary, "a compiler").unwrap();
        let pin = Pin {
            commit: commit.trim().into(),
            sha256: sha256(&binary).unwrap(),
            source: source.display().to_string(),
        };
        let packed = tmp.join("pack").join(pin.name());
        std::fs::create_dir_all(&packed).unwrap();
        std::fs::copy(&binary, packed.join("rattle")).unwrap();
        let archive = tmp.join("rattle.tar.xz");
        run(Command::new("tar")
            .args(["--create", "--xz", "--file"])
            .arg(&archive)
            .arg("-C")
            .arg(tmp.join("pack"))
            .arg(pin.name()))
        .unwrap();
        Some((
            pin,
            archive.display().to_string(),
            binary.display().to_string(),
        ))
    }

    #[test]
    fn the_lock_file_names_a_commit_and_a_hash() {
        let pin = Pin::locked();
        let hex = |s: &str| {
            s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        };
        assert!(pin.commit.len() == 40 && hex(&pin.commit));
        assert!(pin.sha256.len() == 64 && hex(&pin.sha256));
    }

    #[test]
    fn installs_from_an_archive_or_a_compiler_and_then_leaves_it() {
        let tmp = tempfile::tempdir().unwrap();
        let Some((pin, archive, binary)) = fixture(tmp.path()) else {
            return;
        };
        for (name, from) in [("one", &archive), ("two", &binary)] {
            let root = tmp.path().join(name);
            let r = install_at(&root, &pin, Some(from), true).unwrap();
            assert_eq!(r.json["action"], "dry-run");
            assert!(!root.exists());
            let r = install_at(&root, &pin, Some(from), false).unwrap();
            assert_eq!(r.json["action"], "installed");
            let home = root.join(pin.short());
            assert_eq!(
                std::fs::read_to_string(home.join("rattle/a.rt")).unwrap(),
                "a"
            );
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(compiler(&home)).unwrap().permissions();
            assert_eq!(mode.mode() & 0o111, 0o111);
            assert!(!root.join(".partial").exists());
            let r = install_at(&root, &pin, Some("/nonexistent"), false).unwrap();
            assert_eq!(r.json["action"], "present");
        }
    }

    #[test]
    fn refuses_another_compiler_or_source_and_leaves_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let Some((mut pin, archive, binary)) = fixture(tmp.path()) else {
            return;
        };
        let root = tmp.path().join("root");
        let good = std::mem::replace(&mut pin.sha256, "0".repeat(64));
        for from in [&archive, &binary] {
            let e = install_at(&root, &pin, Some(from), false).err().unwrap();
            assert!(format!("{e:#}").contains("isn't the expected compiler"));
        }
        pin.sha256 = good;
        pin.commit = "1".repeat(40);
        let e = install_at(&root, &pin, Some(&binary), false).err().unwrap();
        assert!(format!("{e:#}").contains("source"), "{e:#}");
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        let e = install_at(&root, &pin, Some("http://x/y"), false)
            .err()
            .unwrap();
        assert!(format!("{e:#}").contains("only https"));
    }

    #[test]
    fn notices_an_edited_source_or_compiler() {
        let tmp = tempfile::tempdir().unwrap();
        let Some((pin, _, binary)) = fixture(tmp.path()) else {
            return;
        };
        let root = tmp.path().join("root");
        install_at(&root, &pin, Some(&binary), false).unwrap();
        let home = root.join(pin.short());
        assert!(problems(&home, &pin).unwrap().is_empty());
        std::fs::write(home.join("rattle/a.rt"), "b").unwrap();
        std::fs::write(compiler(&home), "another").unwrap();
        let p = problems(&home, &pin).unwrap();
        assert!(
            p.len() == 2 && p[0].contains("rattle/a.rt") && p[1].contains("compiler"),
            "{p:?}"
        );
        // It isn't repaired in place, since the changes may be the user's.
        let e = install_at(&root, &pin, Some(&binary), false).err().unwrap();
        assert!(format!("{e:#}").contains("Delete it"));
        std::fs::remove_dir_all(home.join(".git")).unwrap();
        assert!(problems(&home, &pin).unwrap()[0].contains("commit"));
    }
}
