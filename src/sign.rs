//! Signed locks: who agreed to a contract, and not only which contract it is.
//!
//! The lock's seal shows an edit, but anyone who can write `rattle-anything.json` can lock again,
//! an agent included. A signature needs a key that the agent doesn't have. It is one of OpenSSH's,
//! which many people already have a key for, and that key can sit in a device that asks for a touch.
//! `ssh-keygen` makes and checks it, so nothing here handles a private key.
//!
//! Which keys to trust comes from outside the port's repository, since whoever can edit the port
//! could edit that list too.

use crate::check::Report;
use crate::gate::{self, LockState};
use crate::project::{Lock, Project};
use anyhow::{Context, Result, bail};
use serde_json::json;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Keeps a signature made for something else, such as a git commit, from counting here.
pub const NAMESPACE: &str = "rattle-anything";
/// A file of the keys to trust, for commands that weren't given one.
pub const SIGNERS: &str = "RATTLE_ANYTHING_SIGNERS";

/// The text that is signed. The signer reads the whole contract in it, and the seal covers the rest
/// of the lock. The level isn't in the lock, so it is here: a lower one claims less.
pub fn statement(project: &Project, lock: &Lock) -> String {
    let units: Vec<String> = project.all_units().into_iter().map(|u| u.unit).collect();
    let or_none = |v: Vec<String>| {
        if v.is_empty() {
            "none".to_string()
        } else {
            v.join(", ")
        }
    };
    let counts = |first: usize, rest: &std::collections::BTreeMap<String, usize>| {
        let mut v = Vec::new();
        if first > 0 {
            v.push(format!("{first} ({})", project.manifest.unit));
        }
        v.extend(rest.iter().map(|(u, n)| format!("{n} ({u})")));
        or_none(v)
    };
    format!(
        "I agree to this contract of a port to Rattle.\n\n\
         functions: {}\n\
         level: {}\n\
         recorded inputs it may leave out where the original gives no answer: {}\n\
         recorded inputs it may leave out where the original answers: {}\n\
         axioms allowed: {}\n\
         seal: {}\n\n\
         The contract:\n\n{}\n\
         Compared with:\n\n{}",
        units.join(", "),
        project.manifest.level,
        counts(lock.accepted_excluded, &lock.accepted_units),
        counts(0, &lock.accepted_refused),
        or_none(lock.axioms.clone()),
        lock.seal,
        lock.contract,
        lock.reference
    )
}

/// A folder of its own that only this user can read, removed at the end.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Scratch> {
        let base = std::env::temp_dir();
        for n in 0..100 {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let dir = base.join(format!(
                "rattle-anything-sign-{}-{nanos}-{n}",
                std::process::id()
            ));
            let mut b = std::fs::DirBuilder::new();
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
            // It fails on a folder that exists, which someone else may have made.
            match b.create(&dir) {
                Ok(()) => return Ok(Scratch(dir)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e).with_context(|| dir.display().to_string()),
            }
        }
        bail!("can't make a temporary folder in {}", base.display())
    }

    fn file(&self, name: &str, text: &str) -> Result<PathBuf> {
        let p = self.0.join(name);
        std::fs::write(&p, text).with_context(|| p.display().to_string())?;
        Ok(p)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn keygen() -> Command {
    let mut c = Command::new("ssh-keygen");
    c.arg("-Y");
    c
}

const NO_KEYGEN: &str = "signatures need `ssh-keygen`, which comes with OpenSSH 8.1 or later";

/// Runs `ssh-keygen` with `text` as its input: whether it was content, and what it said.
fn ask(mut c: Command, text: &str) -> Result<(bool, String)> {
    let mut child = c
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context(NO_KEYGEN)?;
    if let Some(mut pipe) = child.stdin.take() {
        // It may give up before it reads all of it, which its status says.
        let _ = std::io::Write::write_all(&mut pipe, text.as_bytes());
    }
    let o = child.wait_with_output()?;
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    Ok((o.status.success(), said))
}

/// `ED25519 key SHA256:..`, from what `ssh-keygen` says of a good signature.
fn key_named(said: &str) -> String {
    said.lines()
        .find(|l| l.starts_with("Good "))
        .and_then(|l| l.rsplit_once(" with "))
        .map_or("a key", |(_, k)| k.trim())
        .to_string()
}

/// The key that made a signature of exactly this text, whoever holds it.
fn made_by(text: &str, signature: &str) -> Result<Option<String>> {
    let dir = Scratch::new()?;
    let sig = dir.file("lock.sig", signature)?;
    let mut c = keygen();
    c.args(["check-novalidate", "-n", NAMESPACE, "-s"])
        .arg(&sig);
    let (ok, said) = ask(c, text)?;
    Ok(ok.then(|| key_named(&said)))
}

/// OpenSSH's list of allowed signers. A line that is a bare public key, as in `id_ed25519.pub` or
/// at `github.com/NAME.keys`, may sign locks and nothing else.
fn allowed(list: &str, namespace: &str) -> String {
    let mut out = String::new();
    for line in list.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let bare = ["ssh-", "ecdsa-", "sk-"].iter().any(|p| t.starts_with(p));
        if bare {
            let key: Vec<&str> = t.split_whitespace().take(2).collect();
            let _ = writeln!(
                out,
                "a-trusted-key namespaces=\"{namespace}\" {}",
                key.join(" ")
            );
        } else {
            let _ = writeln!(out, "{t}");
        }
    }
    out
}

/// Who signed, if a key in `list` did.
pub fn trusted(text: &str, signature: &str, list: &str, namespace: &str) -> Result<Option<String>> {
    let dir = Scratch::new()?;
    let sig = dir.file("lock.sig", signature)?;
    let signers = dir.file("signers", &allowed(list, namespace))?;
    let mut c = keygen();
    c.arg("find-principals")
        .arg("-s")
        .arg(&sig)
        .arg("-f")
        .arg(&signers);
    let (found, names) = ask(c, "")?;
    if !found {
        return Ok(None);
    }
    for name in names.lines().map(str::trim).filter(|n| !n.is_empty()) {
        let mut c = keygen();
        c.args(["verify", "-n", namespace, "-I", name, "-s"])
            .arg(&sig)
            .arg("-f")
            .arg(&signers);
        let (ok, said) = ask(c, text)?;
        if ok {
            let key = key_named(&said);
            return Ok(Some(if name == "a-trusted-key" {
                key
            } else {
                format!("{name}, {key}")
            }));
        }
    }
    Ok(None)
}

/// The list of keys to trust: the one named, or else the environment's.
pub fn signers(named: Option<PathBuf>) -> Option<PathBuf> {
    named.or_else(|| {
        std::env::var_os(SIGNERS)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    })
}

/// The list's text. One in the port's own repository is refused, by its real place and not a link's.
pub fn outside(project: &Project, file: &Path) -> Result<PathBuf> {
    let real = file
        .canonicalize()
        .with_context(|| format!("the keys to trust, {}", file.display()))?;
    let dir = project.dir.canonicalize()?;
    let repo = dir
        .ancestors()
        .find(|d| d.join(".git").exists())
        .unwrap_or(&dir);
    let named = std::path::absolute(file)?;
    if real.starts_with(repo) || named.starts_with(repo) {
        bail!(
            "{} is in the port's own repository, where whoever changes the port can change it too. \
             Keep the keys to trust somewhere else, such as ~/.config/rattle-anything/signers",
            file.display()
        );
    }
    Ok(real)
}

pub fn read_signers(project: &Project, file: &Path) -> Result<String> {
    let real = outside(project, file)?;
    std::fs::read_to_string(&real).with_context(|| real.display().to_string())
}

/// What a lock's signature shows. `ok` is false only where a list of keys was given and none of
/// them signed this lock.
pub struct Signed {
    pub ok: bool,
    pub text: String,
}

/// Looks at the signature of a lock that is otherwise in order.
pub fn check(project: &Project, signers: Option<&Path>) -> Result<Signed> {
    let Some(lock) = &project.manifest.lock else {
        return Ok(Signed {
            ok: signers.is_none(),
            text: "Not locked, so nobody signed it".into(),
        });
    };
    let signature = &lock.signature;
    let Some(file) = signers else {
        return Ok(Signed {
            ok: true,
            text: if signature.is_empty() {
                "Not signed, so this can't tell who locked it".into()
            } else {
                format!(
                    "Signed, but this didn't check by whom: name the keys that you trust with --signers or {SIGNERS}"
                )
            },
        });
    };
    let list = read_signers(project, file)?;
    if signature.is_empty() {
        return Ok(Signed {
            ok: false,
            text: "Not signed, and you asked for a signature. Whoever may agree to it reads it (`contract review`) and signs it (`contract sign`)".into(),
        });
    }
    let text = statement(project, lock);
    Ok(match trusted(&text, signature, &list, NAMESPACE)? {
        Some(who) => Signed {
            ok: true,
            text: format!("Signed by {who}"),
        },
        None => Signed {
            ok: false,
            text: match made_by(&text, signature)? {
                Some(key) => {
                    format!("Signed with {key}, which isn't among the keys that you trust")
                }
                None => {
                    "The signature is of another contract, level or original, or isn't one".into()
                }
            },
        },
    })
}

pub fn sign_text(text: &str, key: &Path, namespace: &str) -> Result<String> {
    let dir = Scratch::new()?;
    let file = dir.file("statement", text)?;
    let status = keygen()
        .args(["sign", "-n", namespace, "-f"])
        .arg(key)
        .arg(&file)
        .stdout(Stdio::null())
        .status()
        .context(NO_KEYGEN)?;
    if !status.success() {
        bail!("not signed: ssh-keygen didn't sign with {}", key.display());
    }
    Ok(std::fs::read_to_string(dir.0.join("statement.sig"))?.replace("\r\n", "\n"))
}

/// How to sign.
pub enum How {
    /// Print the text, to sign it on another device.
    Print,
    /// With this key, through `ssh-keygen`, which asks for its passphrase or touch.
    Key(PathBuf),
    /// Take a signature that was made elsewhere.
    Made(PathBuf),
}

/// Signs the lock, or prints what there is to sign. The user's to run, like `contract lock`.
pub fn sign(project: &mut Project, how: How) -> Result<Report> {
    if !matches!(gate::lock_state(project)?, LockState::Matches) {
        bail!(
            "there is no valid lock to sign: read the contract (`rattle-anything contract review`), then lock it (`contract lock`)"
        );
    }
    let lock = project.manifest.lock.clone().context("not locked")?;
    let text = statement(project, &lock);
    let signature = match how {
        How::Print => {
            return Ok(Report {
                ok: true,
                json: json!({"statement": text}),
                text,
            });
        }
        How::Made(file) => {
            std::fs::read_to_string(&file).with_context(|| file.display().to_string())?
        }
        How::Key(key) => sign_text(&text, &key, NAMESPACE)?,
    };
    let Some(key) = made_by(&text, &signature)? else {
        bail!(
            "not signed: that isn't a signature of this lock. Print the text to sign with `contract sign --print`, and sign it with\n  \
             ssh-keygen -Y sign -n {NAMESPACE} -f KEY FILE"
        );
    };
    if let Some(l) = &mut project.manifest.lock {
        l.signature = signature.replace("\r\n", "\n");
    }
    project.save()?;
    Ok(Report {
        ok: true,
        json: json!({"signed_with": key, "statement": text}),
        text: format!(
            "Signed the lock with {key}. This is what you agreed to:\n\n{text}\n\
             The gate only checks who signed if it knows the keys to trust: `gate --signers FILE`, or {SIGNERS}.\n\
             FILE holds public keys, one to a line, and is kept outside this repository.\n"
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_key_may_sign_locks_only() {
        let list = "# mine\nssh-ed25519 AAAA me@home\n\nsam@example.com ssh-ed25519 BBBB\n";
        assert_eq!(
            allowed(list, NAMESPACE),
            "a-trusted-key namespaces=\"rattle-anything\" ssh-ed25519 AAAA\nsam@example.com ssh-ed25519 BBBB\n"
        );
    }

    #[test]
    fn the_key_is_named_as_ssh_does() {
        let said = "Good \"rattle-anything\" signature for sam with ED25519 key SHA256:abc\n";
        assert_eq!(key_named(said), "ED25519 key SHA256:abc");
        assert_eq!(key_named("nothing"), "a key");
    }
}
