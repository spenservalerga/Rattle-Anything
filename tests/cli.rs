//! End-to-end tests that drive the binary. Tests that need Python, Node or rustc skip
//! themselves when the tool is missing.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn bin() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_rattle-anything"));
    // Not the toolchain that this machine may have installed.
    c.env("XDG_DATA_HOME", "/nonexistent/data");
    c
}

fn has(program: &str) -> bool {
    // Go takes `go version`; the rest take `--version`.
    let flag = if program == "go" {
        "version"
    } else {
        "--version"
    };
    Command::new(program)
        .arg(flag)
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

/// Without Bazel's `bazel-*` links, which lead to gigabytes once a port was built where it is.
fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let p = e.path();
        let name = e.file_name();
        if name.to_string_lossy().starts_with("bazel-") {
            continue;
        }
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
    let mut ports = vec!["examples/ports/larger-rt", "examples/ports/any-type-rt"];
    // The Game of Life, the QR code maker, the prime counter and the ships' guards, which Rattle proved too.
    if has("python3") {
        ports.push("examples/ports/life-rt");
        ports.push("examples/ports/qr-rt");
        ports.push("examples/ports/primes-rt");
        ports.push("examples/ports/ship-rt");
        ports.push("examples/ports/ship-3d-rt");
        // The check that two leaves never touch in the wind.
        ports.push("examples/ports/leaves-rt");
        // A whole program, which Rattle proved from the bytes that it reads to those that it prints.
        ports.push("examples/ports/wc-rt");
        // The same for one that reads the files that its arguments name.
        ports.push("examples/ports/grep-rt");
    }
    // The Quite OK Image format, whose reference code in C returns buffers.
    if has("cc") {
        ports.push("examples/ports/qoi-rt");
    } else {
        eprintln!("skipped qoi-rt: needs cc");
    }
    // The whole of Go's unicode/utf8, which Rattle proved: recording it needs Go.
    if has("go") {
        ports.push("examples/ports/utf8-rt");
    } else {
        eprintln!("skipped utf8-rt: needs go");
    }
    for port in ports {
        let o = run(&["--json", "gate", port, "--runner", "preview"], tmp.path());
        assert_eq!(o.status.code(), Some(1), "{port}: {}", text(&o));
        let v: Value = serde_json::from_slice(&o.stdout).unwrap();
        let steps = v["result"]["steps"].as_array().unwrap();
        for s in steps {
            // Only Rattle can check a proof, and what a `requires` allows, which utf8-rt has.
            let expect = if s["name"] == "proofs" || s["name"] == "requires" {
                "fail"
            } else {
                "pass"
            };
            assert_eq!(s["status"], expect, "{port}: {s}");
        }
    }
}

#[test]
fn the_unproved_runner_never_passes_the_gate() {
    if !has("rustc") || !cfg!(unix) {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    copy_dir(&repo().join("examples"), &tmp.path().join("examples"));
    let dir = tmp.path().join("examples/ports/larger-rt");
    // Without a compiler, it says how to get one.
    let o = bin()
        .args(["diff", "examples/ports/larger-rt", "--runner", "unproved"])
        .env_remove("RATTLE_HOME")
        .env_remove("RATTLE_COMPILER")
        .env("PATH", "/nonexistent")
        .current_dir(tmp.path())
        .output()
        .unwrap();
    assert!(!o.status.success());
    assert!(text(&o).contains("RATTLE_COMPILER"), "{}", text(&o));
    // A stand-in for Rattle's compiler: every step "builds" the preview's harness, so the
    // behavior checks pass and only the proofs are left. It logs the steps it is asked for.
    let o = run(
        &["diff", "examples/ports/larger-rt", "--runner", "preview"],
        tmp.path(),
    );
    assert!(o.status.success(), "{}", text(&o));
    let preview = dir.join(".rattle-anything/preview/harness");
    let home = tmp.path().join("home");
    std::fs::create_dir_all(home.join("rattle/library/core/src")).unwrap();
    std::fs::write(home.join("rattle/library/core/src/lib.rt"), "").unwrap();
    let fake = tmp.path().join("fake-rattle");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\necho \"$*\" >> {}\nwhile [ \"$1\" != --output ]; do shift; done\ncp {} \"$2\"\n",
            tmp.path().join("steps.log").display(),
            preview.display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let o = bin()
        .args([
            "--json",
            "gate",
            "examples/ports/larger-rt",
            "--runner",
            "unproved",
        ])
        .env("RATTLE_HOME", &home)
        .env("RATTLE_COMPILER", &fake)
        .env("RATTLE_ANYTHING_CACHE", tmp.path().join("cache"))
        .current_dir(tmp.path())
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    // The steps of Rattle's bootstrap: the standard library into the cache, then the port and
    // the harness, then a link with no proofs.
    let log = std::fs::read_to_string(tmp.path().join("steps.log")).unwrap();
    assert!(
        log.contains(
            "interface --library-crates core,os,access,heap,global,alloc,std --crate-name core"
        ),
        "{log}"
    );
    assert!(
        log.contains("object --library-crates") && log.contains("--baseline"),
        "{log}"
    );
    assert!(log.contains("--crate-name port"), "{log}");
    assert!(log.contains("link --unproved"), "{log}");
    assert!(tmp.path().join("cache/library").is_dir(), "{log}");
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["result"]["passed"], false);
    for s in v["result"]["steps"].as_array().unwrap() {
        let expect = if s["name"] == "proofs" {
            "fail"
        } else {
            "pass"
        };
        assert_eq!(s["status"], expect, "{s}");
    }
}

#[test]
fn status_says_where_a_port_stands() {
    let tmp = tempfile::tempdir().unwrap();
    copy_dir(&repo().join("examples"), &tmp.path().join("examples"));
    let o = run(&["status", "examples/ports/larger-rt"], tmp.path());
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("larger  120 cases"), "{}", text(&o));
    assert!(text(&o).contains("locked, unchanged"), "{}", text(&o));
    if has("python3") {
        let orig = repo().join("examples/originals/geometry.py");
        let o = run(
            &["bridge", orig.to_str().unwrap(), "--all", "--out", "g"],
            tmp.path(),
        );
        assert!(o.status.success(), "{}", text(&o));
        let o = run(&["--json", "status", "g"], tmp.path());
        let v: Value = serde_json::from_slice(&o.stdout).unwrap();
        assert!(
            v["result"]["next"]
                .as_str()
                .unwrap()
                .starts_with("record the original"),
            "{v}"
        );
        let o = run(&["record", "g", "--cases", "20"], tmp.path());
        assert!(o.status.success(), "{}", text(&o));
        let o = run(&["--json", "status", "g"], tmp.path());
        let v: Value = serde_json::from_slice(&o.stdout).unwrap();
        assert!(
            v["result"]["next"]
                .as_str()
                .unwrap()
                .starts_with("write the port"),
            "{v}"
        );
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

/// The example port, alone, in a temporary folder.
fn example(tmp: &Path) -> PathBuf {
    copy_dir(&repo().join("examples"), &tmp.join("examples"));
    tmp.join("examples/ports/larger-rt")
}

/// Runs the gate with the preview runner, and gives each step's status and detail by name.
fn gate_steps(port: &Path) -> std::collections::HashMap<String, (String, String)> {
    let o = run(&["gate", ".", "--runner", "preview", "--json"], port);
    let v: Value = serde_json::from_slice(&o.stdout).unwrap_or_else(|_| panic!("{}", text(&o)));
    v["result"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            let t = |k: &str| s[k].as_str().unwrap().to_string();
            (t("name"), (t("status"), t("detail")))
        })
        .collect()
}

fn replace(file: &Path, from: &str, to: &str) {
    let text = std::fs::read_to_string(file).unwrap();
    assert!(text.contains(from), "{from} in {}", file.display());
    std::fs::write(file, text.replacen(from, to, 1)).unwrap();
}

#[test]
fn no_spelling_of_a_skipped_proof_passes() {
    if !has("rustc") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let port = example(tmp.path());
    assert_eq!(gate_steps(&port)["lint"].0, "pass");
    let build = port.join("BUILD.bazel");
    let honest = std::fs::read_to_string(&build).unwrap();
    for cheat in ["proved = False,", "proved = not True,", "proved = 0 > 1,"] {
        std::fs::write(
            &build,
            honest.replace("\n)\n", &format!("\n    {cheat}\n)\n")),
        )
        .unwrap();
        let (status, detail) = gate_steps(&port)["lint"].clone();
        assert_eq!(status, "fail", "{cheat}");
        assert!(detail.contains("RA012 BUILD.bazel"), "{detail}");
    }
    // The way back is the one that the message names.
    let o = run(&["bridge", "--refresh", "."], &port);
    assert!(o.status.success(), "{}", text(&o));
    assert_eq!(gate_steps(&port)["lint"].0, "pass");
}

#[test]
fn a_requires_must_be_shown_to_allow_the_recording() {
    if !has("rustc") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let port = example(tmp.path());
    assert!(!gate_steps(&port).contains_key("requires"));
    // The user even locks it: the lock isn't what says that the port takes every input.
    for clause in [
        "requires { x < x }",
        "requires* { x < x }",
        "requires r { x < x }",
    ] {
        let lib = port.join("src/lib.rt");
        let honest = std::fs::read_to_string(&lib).unwrap();
        replace(&lib, "    ensures", &format!("    {clause}\n    ensures"));
        assert!(run(&["contract", "lock", "."], &port).status.success());
        let steps = gate_steps(&port);
        assert_eq!(steps["contract"].0, "pass");
        let (status, detail) = &steps["requires"];
        assert_eq!(status, "fail", "{clause}");
        assert!(detail.contains("Only Rattle can tell"), "{detail}");
        assert!(!steps["domain"].1.contains("in the port's domain"));
        std::fs::write(&lib, honest).unwrap();
    }
}

#[test]
fn the_lock_covers_what_the_contract_names() {
    let tmp = tempfile::tempdir().unwrap();
    let port = example(tmp.path());
    let lib = port.join("src/lib.rt");
    replace(&lib, "#[total]", "pub const LIMIT: u8 = 10;\n\n#[total]");
    replace(
        &lib,
        "    ensures",
        "    ensures { x ≤ types.LIMIT }\n    ensures",
    );
    std::fs::create_dir_all(port.join("lemmas")).unwrap();
    let lemmas = port.join("lemmas/Lib.antt");
    std::fs::write(&lemmas, "abbrev pub helper : ℕ → ℕ\nhelper x = x\n").unwrap();
    assert!(run(&["contract", "lock", "."], &port).status.success());
    let unchanged = || run(&["contract", "check", "."], &port).status.success();
    assert!(unchanged());

    // A helper function's own proof covers it, so adding one needs no new review.
    let locked = std::fs::read_to_string(&lib).unwrap();
    std::fs::write(&lib, format!("{locked}\nfn helper(x: u8) -> u8 {{ x }}\n")).unwrap();
    assert!(unchanged());
    std::fs::write(&lib, &locked).unwrap();

    replace(&lib, "LIMIT: u8 = 10", "LIMIT: u8 = 255");
    assert!(!unchanged(), "a constant that the contract names");
    std::fs::write(&lib, &locked).unwrap();

    replace(&lemmas, "helper x = x", "helper x = 0");
    assert!(!unchanged(), "a definition in lemmas/");
    replace(&lemmas, "helper x = 0", "helper x = x");

    replace(&lib, "\n{\n", "\n    spec { p }\n    requires { ⊥ }\n{\n");
    assert!(!unchanged(), "a clause after `spec`");
    let shown = text(&run(&["contract", "show", "."], &port));
    assert!(shown.contains("requires { ⊥ }"), "{shown}");
}

#[test]
fn the_lock_covers_the_original_and_itself() {
    if !has("rustc") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let port = example(tmp.path());
    let manifest = port.join("rattle-anything.json");
    let locked = std::fs::read_to_string(&manifest).unwrap();
    let originals = tmp.path().join("examples/originals");
    assert_eq!(gate_steps(&port)["contract"].0, "pass");

    // Another original, that a wrong port matches.
    std::fs::copy(originals.join("larger.rs"), originals.join("other.rs")).unwrap();
    replace(&originals.join("other.rs"), "x < y", "x > y");
    replace(&manifest, "originals/larger.rs", "originals/other.rs");
    let (status, detail) = gate_steps(&port)["contract"].clone();
    assert_eq!(status, "fail");
    assert!(detail.contains("+   file: other.rs, sha256"), "{detail}");
    std::fs::write(&manifest, &locked).unwrap();

    // The same original, changed.
    let original = std::fs::read_to_string(originals.join("larger.rs")).unwrap();
    replace(&originals.join("larger.rs"), "x < y", "x > y");
    assert_eq!(gate_steps(&port)["contract"].0, "fail");
    // Line endings are git's business.
    std::fs::write(originals.join("larger.rs"), original.replace('\n', "\r\n")).unwrap();
    assert_eq!(gate_steps(&port)["contract"].0, "pass");
    std::fs::write(originals.join("larger.rs"), &original).unwrap();

    // What the user accepted, changed by hand; and a lock that doesn't say what it covers.
    replace(
        &manifest,
        "\"accepted_excluded\": 0",
        "\"accepted_excluded\": 7",
    );
    let (status, detail) = gate_steps(&port)["contract"].clone();
    assert_eq!(status, "fail");
    assert!(detail.contains("was edited"), "{detail}");
    // Locking again doesn't keep the edited count.
    let o = run(&["contract", "lock", "."], &port);
    assert!(text(&o).contains("nothing it accepted carries over"));
    let relocked: Value =
        serde_json::from_str(&std::fs::read_to_string(&manifest).unwrap()).unwrap();
    assert_eq!(relocked["lock"]["accepted_excluded"], 0);
    let mut old: Value = serde_json::from_str(&locked).unwrap();
    old["lock"].as_object_mut().unwrap().remove("seal");
    std::fs::write(&manifest, old.to_string()).unwrap();
    assert!(
        gate_steps(&port)["contract"]
            .1
            .contains("didn't record the original")
    );

    // Every level that proves something needs the lock.
    old["lock"] = Value::Null;
    old["level"] = "panic-free".into();
    std::fs::write(&manifest, old.to_string()).unwrap();
    assert_eq!(gate_steps(&port)["contract"].0, "fail");
}

/// A new key pair in `dir`, with no passphrase.
fn ssh_key(dir: &Path, name: &str) -> PathBuf {
    let key = dir.join(name);
    let made = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", name, "-f"])
        .arg(&key)
        .status()
        .unwrap();
    assert!(made.success());
    key
}

#[test]
fn a_signed_lock_shows_who_agreed() {
    // It has no --version, but only has to start.
    if !has("rustc") || Command::new("ssh-keygen").arg("-?").output().is_err() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let port = example(&tmp.path().join("repo"));
    std::fs::create_dir(tmp.path().join("repo/.git")).unwrap();
    let mine = ssh_key(tmp.path(), "mine");
    let theirs = ssh_key(tmp.path(), "theirs");
    let signers = tmp.path().join("mine.pub");
    let signers = signers.to_str().unwrap();
    let manifest = port.join("rattle-anything.json");
    let sign = |key: &Path| {
        run(
            &["contract", "sign", ".", "--key", key.to_str().unwrap()],
            &port,
        )
    };
    let check = |keys: &str| {
        let o = run(&["contract", "check", ".", "--signers", keys], &port);
        (o.status.success(), text(&o))
    };
    let refused = |why: &str| {
        let (ok, said) = check(signers);
        assert!(!ok && said.contains(why), "{why}: {said}");
    };

    // Without a list of keys all goes on as before, but it says what it can't tell.
    let o = run(&["contract", "check", "."], &port);
    assert!(o.status.success() && text(&o).contains("can't tell who locked it"));
    refused("Not signed, and you asked for a signature");

    let o = sign(&mine);
    assert!(o.status.success(), "{}", text(&o));
    let (ok, said) = check(signers);
    assert!(
        ok && said.contains("Signed by ED25519 key SHA256:"),
        "{said}"
    );
    let o = run(&["contract", "check", "."], &port);
    assert!(o.status.success() && text(&o).contains("didn't check by whom"));
    let signed = std::fs::read_to_string(&manifest).unwrap();

    // The gate asks too, and so does the environment.
    let steps = |keys: &str| {
        let o = bin()
            .args(["gate", ".", "--runner", "preview", "--json"])
            .env("RATTLE_ANYTHING_SIGNERS", keys)
            .current_dir(&port)
            .output()
            .unwrap();
        let v: Value = serde_json::from_slice(&o.stdout).unwrap();
        let s = v["result"]["steps"].as_array().unwrap().iter();
        let s = s.clone().find(|s| s["name"] == "contract").unwrap().clone();
        (s["status"].clone(), s["detail"].to_string())
    };
    assert_eq!(steps(signers).0, "pass");
    let other = tmp.path().join("theirs.pub");
    let (status, detail) = steps(other.to_str().unwrap());
    assert!(
        status == "fail" && detail.contains("isn't among the keys"),
        "{detail}"
    );

    // Another contract, locked again: the lock alone takes it, and the signature is gone.
    let lib = port.join("src/lib.rt");
    let honest = std::fs::read_to_string(&lib).unwrap();
    replace(&lib, "    ensures", "    requires { x < x }\n    ensures");
    assert!(run(&["contract", "lock", "."], &port).status.success());
    assert!(run(&["contract", "check", "."], &port).status.success());
    refused("Not signed");
    // With the old signature put back.
    let old: Value = serde_json::from_str(&signed).unwrap();
    let mut now: Value =
        serde_json::from_str(&std::fs::read_to_string(&manifest).unwrap()).unwrap();
    now["lock"]["signature"] = old["lock"]["signature"].clone();
    std::fs::write(&manifest, now.to_string()).unwrap();
    refused("The signature is of another contract");
    // Or signed by someone else.
    assert!(sign(&theirs).status.success());
    refused("isn't among the keys that you trust");
    std::fs::write(&lib, &honest).unwrap();

    // A lower level claims less, though the lock is the same.
    std::fs::write(&manifest, &signed).unwrap();
    assert!(check(signers).0);
    let mut low = old.clone();
    low["level"] = "total".into();
    std::fs::write(&manifest, low.to_string()).unwrap();
    assert!(run(&["contract", "check", "."], &port).status.success());
    refused("The signature is of another contract, level");
    // At L0, where the gate needs no lock, it still needs the signature that was asked for.
    low["level"] = "safe".into();
    low["lock"] = Value::Null;
    std::fs::write(&manifest, low.to_string()).unwrap();
    refused("NOT LOCKED, so nobody signed it");
    assert_eq!(steps(signers).0, "fail");
    std::fs::write(&manifest, &signed).unwrap();

    // A list of keys beside the port could be the agent's, by a link too.
    let inside = port.join("signers");
    std::fs::copy(signers, &inside).unwrap();
    refused_list(&check(inside.to_str().unwrap()));
    #[cfg(unix)]
    {
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&inside, &link).unwrap();
        refused_list(&check(link.to_str().unwrap()));
        let link = port.join("link");
        std::os::unix::fs::symlink(signers, &link).unwrap();
        refused_list(&check(link.to_str().unwrap()));
    }

    // Signed elsewhere: the text goes there, and the signature comes back.
    std::fs::write(&manifest, &signed).unwrap();
    assert!(run(&["contract", "lock", "."], &port).status.success());
    let o = run(&["contract", "sign", ".", "--print"], &port);
    let statement = tmp.path().join("statement");
    std::fs::write(&statement, &o.stdout).unwrap();
    let made = |namespace: &str| {
        let _ = std::fs::remove_file(tmp.path().join("statement.sig"));
        let o = Command::new("ssh-keygen")
            .args(["-Y", "sign", "-n", namespace, "-f"])
            .args([&mine, &statement])
            .output()
            .unwrap();
        assert!(o.status.success());
        let sig = tmp.path().join("statement.sig");
        run(
            &[
                "contract",
                "sign",
                ".",
                "--signature",
                sig.to_str().unwrap(),
            ],
            &port,
        )
    };
    // One made for something else doesn't count.
    let o = made("git");
    assert!(!o.status.success() && text(&o).contains("isn't a signature of this lock"));
    refused("Not signed");
    assert!(made("rattle-anything").status.success());
    assert!(check(signers).0);

    // OpenSSH's own format names who it is.
    let public = std::fs::read_to_string(tmp.path().join("mine.pub")).unwrap();
    let named = tmp.path().join("named");
    std::fs::write(&named, format!("sam@example.com {public}")).unwrap();
    let (ok, said) = check(named.to_str().unwrap());
    assert!(
        ok && said.contains("Signed by sam@example.com, ED25519"),
        "{said}"
    );

    // Nothing to sign while the contract differs from its lock.
    replace(&lib, "    ensures", "    requires { x < x }\n    ensures");
    let o = sign(&mine);
    assert!(!o.status.success() && text(&o).contains("no valid lock to sign"));
}

fn refused_list((ok, said): &(bool, String)) {
    assert!(
        !ok && said.contains("in the port's own repository"),
        "{said}"
    );
}

#[test]
fn trust_says_what_a_port_rests_on() {
    if !has("rustc") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let port = example(tmp.path());
    let _ = std::fs::remove_file(port.join(".rattle-anything/gate.json"));
    let page = || {
        let o = run(&["trust", "."], &port);
        assert!(o.status.success(), "{}", text(&o));
        text(&o)
    };
    let said = page();
    for part in [
        "Nothing here was checked on this machine yet",
        "What the proofs are to show",
        "no current gate results",
        "locked and unchanged. Not signed",
        "assumed without proof: none",
        "What is taken on trust",
        "runs out of stack",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
    // A preview proves nothing, and the page doesn't say that it did.
    assert!(
        run(&["diff", ".", "--runner", "preview"], &port)
            .status
            .success()
    );
    run(&["gate", ".", "--runner", "preview"], &port);
    let said = page();
    assert!(said.contains("The proofs aren't checked"), "{said}");
    // A gate that passed says nothing about a file that changed after it.
    let state = port.join(".rattle-anything/gate.json");
    let mut passed: Value = serde_json::from_slice(&std::fs::read(&state).unwrap()).unwrap();
    passed["passed"] = json!(true);
    passed["steps"] = json!([{"name": "proofs", "status": "pass"}]);
    std::fs::write(&state, passed.to_string()).unwrap();
    let said = page();
    assert!(said.contains("last gate on this machine passed"), "{said}");
    assert!(said.contains("## What Rattle proved"), "{said}");
    let status = || text(&run(&["status", "."], &port));
    assert!(status().contains("done: the gate passed"));
    // Removing a proof leaves no newer file to notice by timestamp.
    std::fs::remove_file(port.join("proofs/Lib.antt")).unwrap();
    assert!(!status().contains("done: the gate passed"));
    let said = page();
    assert!(said.contains("last gate result is stale"), "{said}");
    assert!(said.contains("What the proofs are to show"), "{said}");
}

#[test]
fn junit_reports_gate_failures_and_setup_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let args = [
        "--json", "gate", "--runner", "preview", "--junit", "gate.xml",
    ];
    let setup = run(&args, dir);
    assert_eq!(setup.status.code(), Some(2));
    let xml = std::fs::read_to_string(dir.join("gate.xml")).unwrap();
    assert!(
        xml.contains(r#"tests="1" failures="0" errors="1""#),
        "{xml}"
    );
    assert!(xml.contains("rattle-anything.json"));
    if !has("rustc") {
        return;
    }
    let port = example(dir);
    let out = run(&args, &port);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    let gate: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(gate["result"]["lock_status"], "matches");
    let steps = gate["result"]["steps"].as_array().unwrap();
    let xml = std::fs::read_to_string(port.join("gate.xml")).unwrap();
    assert_eq!(xml.matches("<testcase ").count(), steps.len());
    assert_eq!(
        xml.matches("<failure ").count(),
        steps.iter().filter(|s| s["status"] == "fail").count()
    );
    assert!(xml.contains(r#"name="lock_status" value="matches""#));
    assert!(xml.contains("proofs failed"));
    assert!(xml.contains(gate["result"]["fingerprint"].as_str().unwrap()));
    if has("python3") {
        let status=Command::new("python3").args(["-c","import xml.etree.ElementTree as ET; t = ET.parse('gate.xml'); assert t.find(\"testcase[@name='proofs']/failure\") is not None"]).current_dir(&port).status().unwrap();
        assert!(status.success());
    }
}

#[test]
fn status_and_trust_report_only_current_comparisons() {
    if !has("rustc") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let port = example(tmp.path());
    let report = |cmd| {
        let o = run(&["--json", cmd, "."], &port);
        assert!(o.status.success(), "{}", text(&o));
        serde_json::from_slice::<Value>(&o.stdout).unwrap()["result"].clone()
    };
    assert!(
        run(&["diff", ".", "--runner", "preview"], &port)
            .status
            .success()
    );
    assert_eq!(gate_steps(&port)["recorded"].0, "pass");
    let current = report("status");
    assert_eq!(current["units"][0]["last_diff"]["matched"], 120);
    assert_eq!(current["gate_stale"], false);
    assert_eq!(
        report("trust")["comparisons"]["larger"]["recorded"]["matched"],
        120
    );

    let stale = || {
        let status = report("status");
        assert_eq!(status["gate_stale"], true);
        assert!(status["last_gate"].is_null());
        assert!(status["units"][0]["last_diff"].is_null());
        assert_eq!(status["units"][0]["diff_stale"], true);
        assert!(
            status["next"].as_str().unwrap().contains("diff"),
            "{status}"
        );
        let trust = report("trust");
        assert_eq!(trust["gate_current"], false);
        assert_eq!(trust["gate_passed"], false);
        assert!(trust["comparisons"].is_null());
    };
    for file in [
        ".rattle-anything/cases.jsonl",
        "MODULE.bazel",
        "../../originals/larger.rs",
        "rattle-anything.json",
    ] {
        let path = port.join(file);
        let before = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, format!("{before}\n")).unwrap();
        stale();
        std::fs::write(&path, before).unwrap();
        assert_eq!(report("status")["gate_stale"], false);
    }
    replace(&port.join("src/lib.rt"), "if x < y", "if x > y");
    stale();
    assert_eq!(gate_steps(&port)["recorded"].0, "fail");
    let gate = report("status")["last_gate"].clone();
    let trust = report("trust");
    assert_eq!(trust["comparisons"], gate["comparisons"]);
    let counts = &trust["comparisons"]["larger"];
    assert_eq!(counts["recorded"]["matched"], 9);
    assert_eq!(counts["recorded"]["mismatched"], 111);
    assert!(counts["held_out"]["mismatched"].as_u64().unwrap() > 0);
    let page = text(&run(&["trust", "."], &port));
    assert!(page.contains("9/120 recorded inputs match"), "{page}");
    assert!(page.contains("distinct held-out inputs"), "{page}");

    // Older versions stored no fingerprint.
    std::fs::write(
        port.join(".rattle-anything/gate.json"),
        r#"{"passed":true}"#,
    )
    .unwrap();
    stale();
}

#[test]
fn an_edited_recording_fails_the_gate() {
    if !has("rustc") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let port = example(tmp.path());
    // Wrong on one recorded input, with the recording edited to agree.
    replace(
        &port.join("src/lib.rt"),
        "if x < y",
        "if x == 7 && y == 0 { 0 } else if x < y",
    );
    replace(
        &port.join(".rattle-anything/cases.jsonl"),
        r#""args":[7,0],"expect":{"ok":7}"#,
        r#""args":[7,0],"expect":{"ok":0}"#,
    );
    let steps = gate_steps(&port);
    assert_eq!(steps["held-out"].0, "pass", "held-out inputs can't see it");
    let (status, detail) = &steps["recorded"];
    assert_eq!(status, "fail");
    assert!(
        detail.contains("larger(7, 0): recorded 0, but the original now gives 7"),
        "{detail}"
    );
}

#[test]
fn inputs_that_timed_out_need_the_users_word() {
    if !has("rustc") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let port = example(tmp.path());
    let cases = port.join(".rattle-anything/cases.jsonl");
    let text = std::fs::read_to_string(&cases).unwrap();
    let slow: String = text
        .lines()
        .enumerate()
        .map(|(i, l)| {
            let mut v: Value = serde_json::from_str(l).unwrap();
            if i > 0 {
                v["expect"] = serde_json::json!({"timeout": "no answer in 10s"});
            }
            format!("{v}\n")
        })
        .collect();
    let n = text.lines().count() - 1;
    std::fs::write(&cases, slow).unwrap();
    let (status, detail) = gate_steps(&port)["domain"].clone();
    assert_eq!(status, "fail");
    assert!(
        detail.contains(&format!("{n} recorded inputs where the original timed out")),
        "{detail}"
    );
    let o = run(&["diff", ".", "--runner", "preview"], &port);
    assert!(String::from_utf8_lossy(&o.stdout).contains(&format!("{n} NOT COMPARED")));
    let accept = n.to_string();
    let o = run(
        &["contract", "lock", ".", "--accept-excluded", &accept],
        &port,
    );
    assert!(o.status.success());
    assert_eq!(gate_steps(&port)["domain"].0, "pass");
}

#[cfg(unix)]
#[test]
fn a_killed_mutate_leaves_the_port_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let port = example(tmp.path());
    let lib = port.join("src/lib.rt");
    let before = std::fs::read_to_string(&lib).unwrap();
    // A port command that never answers holds the run at its first mutant.
    let mut child = bin()
        .args(["mutate", ".", "--runner", "cmd:sleep 20"])
        .current_dir(&port)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let copy = port.join(".rattle-anything/mutate/src/lib.rt");
    let planted = (0..100).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(100));
        std::fs::read_to_string(&copy).is_ok_and(|t| !t.is_empty() && t != before)
    });
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(planted, "the mutant is in the copy");
    assert_eq!(std::fs::read_to_string(&lib).unwrap(), before);

    // The next run clears what that one left. A port that doesn't compile tests no mutant.
    if has("rustc") {
        replace(&lib, "if x < y", "if nothing < y");
        let o = run(&["mutate", ".", "--runner", "preview"], &port);
        assert!(!o.status.success());
        assert!(text(&o).contains("No mutant was tested"), "{}", text(&o));
        assert!(!port.join(".rattle-anything/mutate").exists());
    }
}

#[test]
fn a_review_wants_plain_words() {
    let tmp = tempfile::tempdir().unwrap();
    let port = example(tmp.path());
    let review = || {
        bin()
            .args(["contract", "review", "."])
            .current_dir(&port)
            .env("RATTLE_HOME", tmp.path().join("none"))
            .output()
            .unwrap()
    };
    let o = review();
    assert!(o.status.success(), "{}", text(&o));
    for part in [
        "- The answer is the larger of the two numbers",
        "`ensures { result ≡ specs.larger x y }`",
        "- `larger`: What `larger` returns",
        "`larger(0, 0)` = `0`",
        "It allows only one answer to each input (a clause says what it is)",
    ] {
        assert!(text(&o).contains(part), "{part}\n{}", text(&o));
    }

    // Without the words, it says which clause needs them. The words aren't in the lock.
    let lib = port.join("src/lib.rt");
    let src = std::fs::read_to_string(&lib).unwrap();
    let bare: Vec<&str> = src
        .lines()
        .filter(|l| !l.starts_with("    // The answer"))
        .collect();
    std::fs::write(&lib, bare.join("\n") + "\n").unwrap();
    let o = review();
    assert!(!o.status.success());
    assert!(
        text(&o).contains("**1 part is without plain words.**"),
        "{}",
        text(&o)
    );
    assert!(text(&o).contains("This contract is locked, and is as it was then."));

    // A clause that only says what follows from an answer doesn't settle it, and only Rattle can tell more.
    let weak = src.replace("result ≡ specs.larger x y", "result ≡ 0 → x ≡ 0");
    std::fs::write(&lib, weak).unwrap();
    let o = review();
    assert!(
        text(&o).contains("**This contract changed since it was locked.**"),
        "{}",
        text(&o)
    );
    assert!(
        text(&o).contains("Not known: only Rattle can tell"),
        "{}",
        text(&o)
    );
}

/// A program `name` in its own folder, which prints `says` and fails. Returns a PATH that has it first.
#[cfg(unix)]
fn failing(dir: &Path, name: &str, says: &str) -> std::ffi::OsString {
    use std::os::unix::fs::PermissionsExt;
    let bin = dir.join(format!("fake-{name}"));
    std::fs::create_dir_all(&bin).unwrap();
    let script = format!("#!/bin/sh\ncat >&2 <<'END'\n{says}\nEND\nexit 1\n");
    std::fs::write(bin.join(name), script).unwrap();
    let mode = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(bin.join(name), mode).unwrap();
    let mut path = bin.into_os_string();
    path.push(":");
    path.push(std::env::var_os("PATH").unwrap());
    path
}

#[cfg(unix)]
#[test]
fn a_full_disk_refuses_no_mutant() {
    if !has("rustc") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let port = example(tmp.path());
    let home = tmp.path().join("rattle-home");
    std::fs::create_dir_all(home.join("rattle/build")).unwrap();
    std::fs::write(home.join("rattle/build/rattle"), "").unwrap();
    let mutate = |path: &std::ffi::OsStr, proofs: &[&str]| {
        bin()
            .args(["mutate", ".", "--runner", "preview", "--max", "2"])
            .args(proofs)
            .current_dir(&port)
            .env("PATH", path)
            .env("RATTLE_HOME", &home)
            .output()
            .unwrap()
    };
    let full = "error: failed to write lib.rlib: No space left on device (os error 28)";

    // While the port compiles, and then while its proof is checked.
    let o = mutate(&failing(tmp.path(), "rustc", full), &[]);
    assert!(!o.status.success());
    assert!(
        text(&o).contains("UNTESTED") && !text(&o).contains("doesn't compile"),
        "{}",
        text(&o)
    );
    let o = mutate(&failing(tmp.path(), "bazel", full), &["--proofs"]);
    assert!(!o.status.success());
    assert!(text(&o).contains("No space left on device"), "{}", text(&o));
    assert!(!text(&o).contains("refused by the proof"), "{}", text(&o));

    // An error in the source is a refusal.
    let open = "error: `larger` has goals that its tactic doesn't prove\n  --> src/lib.rt:9:1\n    goal returns, line 12 : a";
    let path = failing(tmp.path(), "bazel", open);
    let o = mutate(&path, &["--proofs"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("refused by the proof"));

    // And `goals` lists what is open.
    let o = bin()
        .args(["goals", "."])
        .current_dir(&port)
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(!o.status.success());
    assert!(
        text(&o).contains("1 goal open, in 1 function"),
        "{}",
        text(&o)
    );
    assert!(text(&o).contains("line 12, returns"), "{}", text(&o));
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

/// Bridges `source` as `f`, builds the preview of `port` in it, and gives its folder.
#[cfg(target_os = "linux")]
fn preview_of(dir: &Path, sig: &str, port: &str) -> std::path::PathBuf {
    std::fs::write(dir.join("f.py"), "def f(xs):\n    return 0\n").unwrap();
    let o = run(&["bridge", "f.py", "f", "--sig", sig, "--out", "p"], dir);
    assert!(o.status.success(), "{}", text(&o));
    let p = dir.join("p");
    std::fs::write(p.join("src/lib.rs"), port).unwrap();
    let o = run(&["stress", ".", "--runner", "cmd:false"], &p);
    assert!(text(&o).contains("f"), "{}", text(&o));
    p
}

/// `stress` compares two builds. Without Rattle's compiler, the other is rustc's build of a port with a bug.
#[test]
#[cfg(target_os = "linux")]
fn stress_finds_what_two_builds_differ_on() {
    if !has("rustc") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let wrong =
        "pub fn f(xs: &[u8]) -> u8 {\n    if xs.len() > 2 && xs[1] == 77 { 1 } else { 0 }\n}\n";
    let p = preview_of(tmp.path(), "fn f(xs: &[u8]) -> u8", wrong);
    let other = tmp.path().join("other");
    std::fs::copy(p.join(".rattle-anything/preview/harness"), &other).unwrap();
    let runner = format!("cmd:{}", other.display());
    let o = run(&["stress", ".", "--runner", &runner], &p);
    assert!(o.status.success(), "{}", text(&o));
    assert!(
        text(&o).contains("gave the same answer to all"),
        "{}",
        text(&o)
    );

    let right = "pub fn f(xs: &[u8]) -> u8 {\n    let _ = xs;\n    0\n}\n";
    std::fs::write(p.join("src/lib.rs"), right).unwrap();
    std::fs::write(tmp.path().join("in.jsonl"), "[[5, 77, 5, 6]]\n").unwrap();
    let args = [
        "stress",
        ".",
        "--runner",
        &runner,
        "--inputs",
        "../in.jsonl",
    ];
    let o = run(&args, &p);
    let said = text(&o);
    assert_eq!(o.status.code(), Some(1), "{said}");
    assert!(said.contains("`f([0, 77, 0])`"), "{said}");
    let said = text(&run(&["trust", "."], &p));
    assert!(said.contains("the two compilers' builds differ"), "{said}");
    std::fs::write(p.join("src/lib.rs"), wrong).unwrap();
    let said = text(&run(&["trust", "."], &p));
    assert!(said.contains("not tried since"), "{said}");
    assert!(!said.contains("the two compilers' builds differ"), "{said}");
}

#[test]
#[cfg(target_os = "linux")]
fn stress_sees_the_stack_grow() {
    if !has("rustc") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let port =
        "pub fn f(xs: &[u8]) -> usize {\n    if xs.is_empty() { 0 } else { 1 + f(&xs[1..]) }\n}\n";
    let p = preview_of(tmp.path(), "fn f(xs: &[u8]) -> usize", port);
    let runner = format!(
        "cmd:{}",
        p.join(".rattle-anything/preview/harness").display()
    );
    let o = run(&["stress", ".", "--runner", &runner, "--json"], &p);
    assert!(o.status.success(), "{}", text(&o));
    let json: Value = serde_json::from_slice(&o.stdout).unwrap();
    let grows = &json["result"]["stack"]["grows"];
    assert_eq!(grows["param"], "xs", "{json}");
    let at = grows["runs_out_at"].as_u64().unwrap();
    assert!((1_000..2_000_000).contains(&at), "{at}");
    let said = text(&run(&["trust", "."], &p));
    assert!(said.contains("out of stack with about"), "{said}");
}

#[test]
fn bridge_and_analyze_warn_about_what_rattle_lacks() {
    let tmp = tempfile::tempdir().unwrap();
    let src = "import re\n\ndef slug(s: str) -> str:\n    return clean(s)\n\ndef clean(s: str) -> str:\n    return re.sub('a', '', s)\n\ndef up(s: str) -> str:\n    return s.upper()\n";
    std::fs::write(tmp.path().join("slug.py"), src).unwrap();
    let said = text(&run(
        &["bridge", "slug.py", "slug", "--out", "a"],
        tmp.path(),
    ));
    let warning = "**regular expressions** (`slug` through `clean`, line 7";
    assert!(
        said.contains("Before you start") && said.contains(warning),
        "{said}"
    );
    let said = text(&run(&["bridge", "slug.py", "up", "--out", "b"], tmp.path()));
    assert!(!said.contains("Before you start"), "{said}");
    let said = text(&run(
        &["bridge", "slug.py", "--all", "--out", "c"],
        tmp.path(),
    ));
    assert!(said.contains(warning), "{said}");
    let said = text(&run(&["analyze", "slug.py"], tmp.path()));
    assert!(
        said.contains("`slug` through `clean`, line 7") && said.contains("Start with `up`"),
        "{said}"
    );
}

#[test]
fn mcp_lists_tools_without_a_lock_tool() {
    let mut child = bin()
        .args(["mcp", "--trusted"])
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
    assert!(tools.contains(&"stress"));
    assert!(!tools.iter().any(|t| t.contains("lock")));
}

#[test]
fn analyze_ranks_examples() {
    let o = run(
        &["--json", "analyze", "examples/originals", "--limit", "100"],
        &repo(),
    );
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

/// Writes `body` in place of the `todo!` that `bridge` put in a port. A copy of the port as
/// bridged is kept beside it, so a port can be filled again.
fn fill_port(file: &Path, body: &str) {
    let pristine = file.with_extension("bridged");
    if !pristine.exists() {
        std::fs::copy(file, &pristine).unwrap();
    }
    let s = std::fs::read_to_string(&pristine).unwrap();
    let start = s.find("{\n    todo!(").expect("a todo! body");
    let end = start + s[start..].find("\n}").unwrap() + 2;
    std::fs::write(file, format!("{}{{\n{body}\n}}{}", &s[..start], &s[end..])).unwrap();
}

#[test]
fn python_structs_and_mutation_round_trip() {
    if !has("python3") || !has("rustc") {
        eprintln!("skipped: needs python3 and rustc");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let orig = repo().join("examples/originals/geometry.py");
    let orig = orig.to_str().unwrap();
    let o = run(&["bridge", orig, "midpoint", "--out", "mid"], tmp.path());
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("fn midpoint(a: &Point, b: &Point) -> Point"));
    let o = run(&["record", "mid", "--cases", "60"], tmp.path());
    assert!(o.status.success(), "{}", text(&o));
    // Truncating division differs from Python's floor division on negative sums.
    fill_port(
        &tmp.path().join("mid/src/lib.rs"),
        "    Point { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 }",
    );
    let o = run(&["diff", "mid", "--runner", "preview"], tmp.path());
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("expected Point { x: "), "{}", text(&o));

    let o = run(
        &[
            "bridge",
            orig,
            "push_sorted",
            "--sig",
            "fn push_sorted(xs: &mut Vec<i64>, x: i64)",
            "--out",
            "push",
        ],
        tmp.path(),
    );
    assert!(o.status.success(), "{}", text(&o));
    let o = run(&["record", "push", "--cases", "40"], tmp.path());
    assert!(o.status.success(), "{}", text(&o));
    fill_port(
        &tmp.path().join("push/src/lib.rs"),
        "    xs.push(x);\n    xs.sort();",
    );
    let o = run(&["diff", "push", "--runner", "preview"], tmp.path());
    assert!(o.status.success(), "{}", text(&o));
    assert!(
        text(&o).contains("40/40 recorded cases match"),
        "{}",
        text(&o)
    );
    // Forgetting to sort is caught through the final value of the `&mut` parameter.
    fill_port(&tmp.path().join("push/src/lib.rs"), "    xs.push(x);");
    let o = run(&["diff", "push", "--runner", "preview"], tmp.path());
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
}

#[test]
fn rust_results_arrays_and_chars_round_trip() {
    if !has("rustc") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let orig = repo().join("examples/originals/inventory.rs");
    for f in ["take", "rotate", "sum4"] {
        let o = run(
            &["bridge", orig.to_str().unwrap(), f, "--out", f],
            tmp.path(),
        );
        assert!(o.status.success(), "{}", text(&o));
        let o = run(&["record", f, "--cases", "50"], tmp.path());
        assert!(o.status.success(), "{}", text(&o));
        let o = run(&["diff", f, "--runner", "preview"], tmp.path());
        assert!(o.status.success(), "{f}: {}", text(&o));
    }
    // An error message that differs is a mismatch: Err values are compared.
    let lib = tmp.path().join("take/src/lib.rs");
    let s = std::fs::read_to_string(&lib).unwrap();
    std::fs::write(&lib, s.replace("only {} of {}", "only {} of {}!")).unwrap();
    let o = run(&["diff", "take", "--runner", "preview"], tmp.path());
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("Err("), "{}", text(&o));
}

#[test]
fn typescript_interfaces_and_inexact_numbers() {
    if !has("node") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let orig = repo().join("examples/originals/shapes.ts");
    let o = run(
        &[
            "--json",
            "bridge",
            orig.to_str().unwrap(),
            "grow",
            "--out",
            "g",
        ],
        tmp.path(),
    );
    assert!(o.status.success(), "{}", text(&o));
    let o = run(&["record", "g", "--cases", "60"], tmp.path());
    assert!(o.status.success(), "{}", text(&o));
    let cases = std::fs::read_to_string(tmp.path().join("g/.rattle-anything/cases.jsonl")).unwrap();
    assert!(cases.contains("past 2^53"), "{cases}");
    assert!(cases.contains("does not fit i32"), "{cases}");
}

/// Replaces the `todo!` body of `function` in `file` with `body`.
fn fill_fn(file: &Path, function: &str, body: &str) {
    let s = std::fs::read_to_string(file).unwrap();
    let at = s.find(&format!("fn {function}(")).expect("the function");
    let start = at + s[at..].find("{\n    todo!(").expect("a todo! body");
    let end = start + s[start..].find("\n}").unwrap() + 2;
    std::fs::write(file, format!("{}{{\n{body}\n}}{}", &s[..start], &s[end..])).unwrap();
}

#[test]
fn several_units_from_two_languages() {
    if !has("python3") || !has("rustc") {
        eprintln!("skipped: needs python3 and rustc");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let py = repo().join("examples/originals/clamp.py");
    let rs = repo().join("examples/originals/inventory.rs");
    let o = run(
        &[
            "bridge",
            py.to_str().unwrap(),
            "clamp",
            "--level",
            "correct",
            "--out",
            "m",
        ],
        tmp.path(),
    );
    assert!(o.status.success(), "{}", text(&o));
    let o = run(
        &["bridge", rs.to_str().unwrap(), "sum4", "--into", "m"],
        tmp.path(),
    );
    assert!(o.status.success(), "{}", text(&o));
    let o = run(
        &["bridge", rs.to_str().unwrap(), "sum4", "--into", "m"],
        tmp.path(),
    );
    assert!(!o.status.success(), "a unit can't be added twice");

    // AnTT wants every `from` line above the first declaration.
    let specs = std::fs::read_to_string(tmp.path().join("m/specs/Lib.antt")).unwrap();
    let first_decl = specs.find("\n-- TODO").unwrap();
    assert!(specs.rfind("\nfrom ").unwrap() < first_decl, "{specs}");
    assert!(
        specs.contains("abbrev pub sum4 : List ℤ → ℤ × Bool"),
        "{specs}"
    );

    let o = run(&["record", "m", "--cases", "40"], tmp.path());
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("== clamp") && text(&o).contains("== sum4"));
    assert!(
        tmp.path()
            .join("m/.rattle-anything/cases-sum4.jsonl")
            .exists()
    );

    let lib = tmp.path().join("m/src/lib.rt");
    fill_fn(
        &lib,
        "clamp",
        "    if x < lo { lo } else if x > hi { hi } else { x }",
    );
    // A Rust original's body comes along; break it at 0.
    let s = std::fs::read_to_string(&lib).unwrap();
    std::fs::write(&lib, s.replace("(s, s < 0)", "(s, s <= 0)")).unwrap();
    let o = run(
        &["diff", "m", "--runner", "preview", "--unit", "clamp"],
        tmp.path(),
    );
    assert!(o.status.success(), "{}", text(&o));
    let o = run(&["diff", "m", "--runner", "preview"], tmp.path());
    assert_eq!(o.status.code(), Some(1), "sum4 differs at 0: {}", text(&o));
    assert!(text(&o).contains("== sum4"), "{}", text(&o));

    // No lock while a contract names a spec that nobody wrote.
    let o = run(&["contract", "lock", "m"], tmp.path());
    assert!(!o.status.success());
    assert!(text(&o).contains("specs.clamp"), "{}", text(&o));
    let s = specs
        .replace("-- abbrev pub clamp", "abbrev pub clamp")
        .replace(
            "-- clamp x lo hi = ?",
            "clamp x lo hi = cond (ltb_ℤ x lo) lo (cond (ltb_ℤ hi x) hi x)",
        )
        .replace("-- abbrev pub sum4", "abbrev pub sum4")
        .replace("-- sum4 v = ?", "sum4 v = (pos 0, false)");
    std::fs::write(tmp.path().join("m/specs/Lib.antt"), s).unwrap();
    let o = run(&["contract", "lock", "m"], tmp.path());
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("`clamp`, `sum4`"), "{}", text(&o));

    let o = run(&["gate", "m", "--runner", "preview"], tmp.path());
    assert_eq!(o.status.code(), Some(1));
    let t = text(&o);
    assert!(
        t.contains("`clamp`: 30/30 match") || t.contains("`clamp`: "),
        "{t}"
    );
    assert!(t.contains("`sum4`: ") && t.contains("--unit clamp"), "{t}");
}

const WC_PORT: &str = r#"pub fn wc(input: &str, args: &[String]) -> (String, u8) {
    let (mut l, mut w, mut c) = (false, false, false);
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-l" => l = true,
            "-w" => w = true,
            "-c" => c = true,
            _ => return (String::new(), 2),
        }
        i += 1;
    }
    if !l && !w && !c {
        l = true;
        w = true;
        c = true;
    }
    let b = input.as_bytes();
    let (mut nl, mut nw, mut in_word) = (0, 0, false);
    let mut j = 0;
    while j < b.len() {
        if b[j] == b'\n' {
            nl += 1;
        }
        if matches!(b[j], b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c) {
            in_word = false;
        } else if !in_word {
            in_word = true;
            nw += 1;
        }
        j += 1;
    }
    let mut parts: Vec<String> = Vec::new();
    if l { parts.push(nl.to_string()); }
    if w { parts.push(nw.to_string()); }
    if c { parts.push(b.len().to_string()); }
    (parts.join(" ") + "\n", 0)
}
"#;

#[test]
fn whole_program_round_trip() {
    if !has("python3") || !has("rustc") {
        eprintln!("skipped: needs python3 and rustc");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let orig = repo().join("examples/originals/wc.py");
    let o = run(
        &[
            "bridge",
            orig.to_str().unwrap(),
            "--program",
            "--args",
            "",
            "--args",
            "-w -c",
            "--args",
            "-x",
            "--out",
            "wc",
        ],
        tmp.path(),
    );
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("fn wc(input: &str, args: &[String]) -> (String, u8)"));
    assert!(tmp.path().join("wc/shell/wc/src/main.rs").exists());
    let o = run(&["record", "wc", "--cases", "80"], tmp.path());
    assert!(o.status.success(), "{}", text(&o));
    assert!(
        text(&o).contains("names `-l` that no recorded argument list uses"),
        "{}",
        text(&o)
    );
    let o = run(
        &[
            "record", "wc", "--cases", "160", "--args", "-l", "--args", "-x",
        ],
        tmp.path(),
    );
    assert!(o.status.success(), "{}", text(&o));
    assert!(
        !text(&o).contains("no recorded argument list uses"),
        "{}",
        text(&o)
    );
    let manifest = std::fs::read_to_string(tmp.path().join("wc/rattle-anything.json")).unwrap();
    let m: serde_json::Value = serde_json::from_str(&manifest).unwrap();
    assert_eq!(
        m["original"]["args"],
        serde_json::json!([[], ["-w", "-c"], ["-x"], ["-l"]]),
        "{manifest}"
    );
    let cases =
        std::fs::read_to_string(tmp.path().join("wc/.rattle-anything/cases.jsonl")).unwrap();
    assert!(cases.contains(r#"["-l"]"#), "{cases}");
    assert!(
        cases.contains(r#"{"ok":["",2]}"#),
        "an unknown flag exits 2: {cases}"
    );

    let lib = tmp.path().join("wc/src/lib.rs");
    // Python's bytes.split() also splits at vertical tab and form feed.
    std::fs::write(&lib, WC_PORT.replace(" | 0x0b | 0x0c", "")).unwrap();
    let o = run(&["diff", "wc", "--runner", "preview"], tmp.path());
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains(r#"wc("v\u{b}t"#), "{}", text(&o));

    std::fs::write(&lib, WC_PORT).unwrap();
    let o = run(&["diff", "wc", "--runner", "preview"], tmp.path());
    assert!(o.status.success(), "{}", text(&o));
    assert!(
        text(&o).contains("through the built program"),
        "{}",
        text(&o)
    );
    let o = run(&["gate", "wc", "--runner", "preview"], tmp.path());
    let t = text(&o);
    assert!(t.contains("pass  program"), "{t}");
    assert!(t.contains("pass  held-out"), "{t}");
}

/// A program that reads files: it is recorded, compared and run in folders of them.
#[test]
fn a_program_that_reads_files() {
    if !has("python3") || !has("rustc") {
        eprintln!("skipped: needs python3 and rustc");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    // `head -n 1` for one file, which says why it can't be read by the number.
    let orig = r#"import os, sys
try:
    data = open(os.fsencode(sys.argv[1]), "rb").read()
except OSError as e:
    sys.stderr.write("first: error %d\n" % e.errno)
    sys.exit(1)
sys.stdout.buffer.write(data.split(b"\n")[0] + b"\n")
"#;
    std::fs::write(tmp.path().join("first.py"), orig).unwrap();
    let ok = |args: &[&str]| {
        let o = run(args, tmp.path());
        assert!(o.status.success(), "{}", text(&o));
        text(&o)
    };
    let t = ok(&[
        "bridge", "first.py", "--files", "--args", "a.txt", "--level", "total", "--out", "first",
    ]);
    assert!(
        t.contains("fn first(files: &[(Vec<u8>, Result<Vec<u8>, u16>)], args: &[Vec<u8>]) -> (Vec<u8>, Vec<u8>, u8)"),
        "{t}"
    );
    let given = r#"[{"-": "in", "a.txt": "one\ntwo"}, ["a.txt"]]
[{"d": {"err": 21}}, ["d"]]
[{}, ["none"]]
"#;
    std::fs::write(tmp.path().join("given.jsonl"), given).unwrap();
    ok(&[
        "record",
        "first",
        "--cases",
        "40",
        "--inputs",
        "given.jsonl",
    ]);
    let cases =
        std::fs::read_to_string(tmp.path().join("first/.rattle-anything/cases.jsonl")).unwrap();
    let said = |t: &str| {
        let bytes: Vec<String> = t.bytes().map(|b| b.to_string()).collect();
        format!("[{}]", bytes.join(","))
    };
    for t in ["one\n", "first: error 21\n", "first: error 2\n"] {
        assert!(cases.contains(&said(t)), "{t}: {cases}");
    }

    let lib = tmp.path().join("first/src/lib.rt");
    let stub = std::fs::read_to_string(&lib).unwrap();
    let port = |which: &str, line: &str| {
        let files = format!("    args.iter().take(1).{which}.cloned().collect()");
        let answer = format!(
            r#"    if files.len() == 0 {{
        return (Vec::new(), Vec::new(), 1);
    }}
    match &files[0].1 {{
        Ok(bytes) => {{
            let mut line: Vec<u8> = bytes.iter().take_while(|b| **b != b'\n').cloned().collect();
            line.push({line});
            (line, Vec::new(), 0)
        }}
        Err(e) => (Vec::new(), format!("first: error {{}}\n", e).into_bytes(), 1),
    }}"#
        );
        let mut bodies = [files, answer].into_iter();
        let mut src = String::new();
        for l in stub.lines() {
            if l.trim_start().starts_with("todo!") {
                src.push_str(&bodies.next().expect("two functions"));
            } else {
                src.push_str(l);
            }
            src.push('\n');
        }
        assert!(bodies.next().is_none(), "{stub}");
        std::fs::write(&lib, src).unwrap();
    };
    port("take(9)", "b'\\n'");
    let t = ok(&["diff", "first", "--runner", "preview"]);
    assert!(t.contains("through the built program"), "{t}");
    assert!(!t.contains("differ"), "{t}");
    // Reading no file is wrong, though the other function is right, and so is a wrong answer.
    for (which, line) in [("take(0)", "b'\\n'"), ("take(9)", "b' '")] {
        port(which, line);
        let o = run(&["diff", "first", "--runner", "preview"], tmp.path());
        assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    }
    // Both functions' contracts are locked.
    port("take(9)", "b'\\n'");
    ok(&["contract", "lock", "first"]);
    let src = std::fs::read_to_string(&lib).unwrap();
    let weaker = src.replacen(
        "#[total]\npub fn first_files",
        "#[never_panics]\npub fn first_files",
        1,
    );
    assert_ne!(src, weaker);
    std::fs::write(&lib, weaker).unwrap();
    let o = run(&["contract", "check", "first"], tmp.path());
    assert!(!o.status.success(), "{}", text(&o));
    // A `requires` on either would leave runs out that anyone can make.
    let narrow = src.replacen(
        "-> Vec<Vec<u8>>\n{",
        "-> Vec<Vec<u8>>\n    requires { length args.now < 9 }\n{",
        1,
    );
    assert_ne!(src, narrow);
    std::fs::write(&lib, narrow).unwrap();
    ok(&["contract", "lock", "first"]);
    ok(&["bridge", "--refresh", "first"]);
    let build = std::fs::read_to_string(tmp.path().join("first/shell/first/BUILD.bazel")).unwrap();
    assert!(build.contains("proved = False"), "{build}");
    let o = run(&["gate", "first", "--runner", "preview"], tmp.path());
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(
        text(&o).contains("a program that reads files takes no `requires`"),
        "{}",
        text(&o)
    );
}

/// A program of raw bytes whose error output counts, and the files of its proved shell.
#[test]
fn a_program_of_bytes_and_errors() {
    if !has("python3") || !has("rustc") {
        eprintln!("skipped: needs python3 and rustc");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let orig = r#"import sys
data = sys.stdin.buffer.read()
if b"\0" in data:
    sys.stderr.write("binary\n")
    sys.exit(1)
sys.stdout.buffer.write(data[::-1])
"#;
    std::fs::write(tmp.path().join("rev.py"), orig).unwrap();
    let ok = |args: &[&str]| {
        let o = run(args, tmp.path());
        assert!(o.status.success(), "{}", text(&o));
        text(&o)
    };
    let t = ok(&[
        "bridge", "rev.py", "--bytes", "--errors", "--level", "total", "--out", "rev",
    ]);
    assert!(
        t.contains("fn rev(input: &[u8], args: &[Vec<u8>]) -> (Vec<u8>, Vec<u8>, u8)"),
        "{t}"
    );
    ok(&["record", "rev", "--cases", "80"]);
    let shell = tmp.path().join("rev/shell/rev");
    let main = std::fs::read_to_string(shell.join("src/main.rt")).unwrap();
    assert!(main.contains("port::rev(input.as_slice(), args.as_slice())"));
    let build = std::fs::read_to_string(shell.join("BUILD.bazel")).unwrap();
    assert!(!build.contains("proved = False"), "{build}");
    let specs = || std::fs::read_to_string(shell.join("specs/Lib.antt")).unwrap();
    assert!(!specs().contains("port.rev"), "no clause says the answer");

    let port = |complaint: &str| {
        let body = format!(
            "    if input.contains(&0) {{\n        return (Vec::new(), b\"{complaint}\".to_vec(), 1);\n    }}\n    let mut out = input.to_vec();\n    out.reverse();\n    (out, Vec::new(), 0)"
        );
        fill_port(&tmp.path().join("rev/src/lib.rt"), &body);
    };
    // Only the error output differs.
    port("binary");
    let o = run(&["diff", "rev", "--runner", "preview"], tmp.path());
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    port("binary\\n");
    let t = ok(&["diff", "rev", "--runner", "preview"]);
    assert!(t.contains("80/80 recorded cases match"), "{t}");
    assert!(t.contains("through the built program"), "{t}");

    // A contract that says the answer changes the shell's claim, so the files are written again.
    let lib = tmp.path().join("rev/src/lib.rt");
    let src = std::fs::read_to_string(&lib).unwrap();
    let with = |clause: &str| {
        let new = src.replacen(
            "Vec<u8>, u8)\n{",
            &format!("Vec<u8>, u8)\n    {clause}\n{{"),
            1,
        );
        assert_ne!(new, src);
        std::fs::write(&lib, new).unwrap();
    };
    with("ensures { result ≡ specs.rev input.now args.now }");
    let o = run(&["lint", "rev"], tmp.path());
    assert!(text(&o).contains("bridge --refresh"), "{}", text(&o));
    ok(&["bridge", "--refresh", "rev"]);
    assert!(specs().contains("answer ≡ port.rev input args"));
    // What a port asks of its input, a program can't promise.
    with("requires { length input.now < 100 }");
    ok(&["bridge", "--refresh", "rev"]);
    let build = std::fs::read_to_string(shell.join("BUILD.bazel")).unwrap();
    assert!(
        build.contains("proved = False") && build.contains("`requires`"),
        "{build}"
    );
    assert!(shell.join("src/main.rs").exists() && !shell.join("src/main.rt").exists());
}

#[test]
fn c_and_go_originals_round_trip() {
    let tmp = tempfile::tempdir().unwrap();
    if has("cc") && has("rustc") {
        let orig = repo().join("examples/originals/stats.c");
        let o = run(
            &["bridge", orig.to_str().unwrap(), "sort_bytes", "--out", "s"],
            tmp.path(),
        );
        assert!(o.status.success(), "{}", text(&o));
        assert!(
            text(&o).contains("fn sort_bytes(xs: &mut [u8])"),
            "{}",
            text(&o)
        );
        let o = run(&["record", "s", "--cases", "40"], tmp.path());
        assert!(o.status.success(), "{}", text(&o));
        // A port that forgets to sort is caught through the slice's final contents.
        fill_port(&tmp.path().join("s/src/lib.rs"), "    let _ = xs;");
        let o = run(&["diff", "s", "--runner", "preview"], tmp.path());
        assert_eq!(o.status.code(), Some(1), "{}", text(&o));
        fill_port(&tmp.path().join("s/src/lib.rs"), "    xs.sort();");
        let o = run(&["diff", "s", "--runner", "preview"], tmp.path());
        assert!(o.status.success(), "{}", text(&o));

        // Structs: by value, nested, and through const and non-const pointers.
        let orig = repo().join("examples/originals/rect.c");
        let o = run(
            &["bridge", orig.to_str().unwrap(), "grow", "--out", "r"],
            tmp.path(),
        );
        assert!(o.status.success(), "{}", text(&o));
        assert!(
            text(&o).contains("fn grow(b: &mut BoxT, k: i32) -> bool"),
            "{}",
            text(&o)
        );
        let o = run(&["record", "r", "--cases", "60"], tmp.path());
        assert!(o.status.success(), "{}", text(&o));
        let good = "    if b.open {\n        return false;\n    }\n    b.lo.x = b.lo.x.wrapping_sub(k);\n    b.lo.y = b.lo.y.wrapping_sub(k);\n    b.hi.x = b.hi.x.wrapping_add(k);\n    b.hi.y = b.hi.y.wrapping_add(k);\n    true";
        fill_port(&tmp.path().join("r/src/lib.rs"), good);
        let o = run(&["diff", "r", "--runner", "preview"], tmp.path());
        assert!(o.status.success(), "{}", text(&o));
        // A port that forgets one corner is caught through the box after the call.
        fill_port(
            &tmp.path().join("r/src/lib.rs"),
            &good.replace("    b.hi.y = b.hi.y.wrapping_add(k);\n", ""),
        );
        let o = run(&["diff", "r", "--runner", "preview"], tmp.path());
        assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    } else {
        eprintln!("skipped the C half: needs cc and rustc");
    }
    if has("go") && has("rustc") {
        let orig = repo().join("examples/originals/textutil.go");
        let o = run(
            &["bridge", orig.to_str().unwrap(), "ParsePort", "--out", "p"],
            tmp.path(),
        );
        assert!(o.status.success(), "{}", text(&o));
        assert!(
            text(&o).contains("fn parse_port(s: &str) -> Result<i64, String>"),
            "{}",
            text(&o)
        );
        let o = run(&["record", "p", "--cases", "40"], tmp.path());
        assert!(o.status.success(), "{}", text(&o));
        let cases =
            std::fs::read_to_string(tmp.path().join("p/.rattle-anything/cases.jsonl")).unwrap();
        assert!(cases.contains(r#"{"err":"not a number"}"#), "{cases}");
        assert!(cases.contains(r#"{"ok":42}"#), "{cases}");
        // The error text is compared too.
        fill_port(
            &tmp.path().join("p/src/lib.rs"),
            "    match s.trim().parse::<i64>() {\n        Ok(n) if (1..=65535).contains(&n) => Ok(n),\n        Ok(_) => Err(\"out of range\".into()),\n        Err(_) => Err(\"bad\".into()),\n    }",
        );
        let o = run(&["diff", "p", "--runner", "preview"], tmp.path());
        assert_eq!(o.status.code(), Some(1), "{}", text(&o));

        // A rune parameter is typed char, and bridge says what that leaves out.
        let runes = tmp.path().join("runes.go");
        std::fs::write(
            &runes,
            "package textutil\n\nfunc IsMark(r rune) bool { return r >= 0x300 && r < 0x370 }\n",
        )
        .unwrap();
        let o = run(
            &["bridge", runes.to_str().unwrap(), "IsMark", "--out", "m"],
            tmp.path(),
        );
        assert!(o.status.success(), "{}", text(&o));
        assert!(
            text(&o).contains("fn is_mark(r: char) -> bool"),
            "{}",
            text(&o)
        );
        assert!(text(&o).contains("--sig and `i32`"), "{}", text(&o));
        let o = run(&["record", "m", "--cases", "60"], tmp.path());
        assert!(o.status.success(), "{}", text(&o));
        // The source's 0x300 and 0x370 are tried, with their neighbours.
        let cases =
            std::fs::read_to_string(tmp.path().join("m/.rattle-anything/cases.jsonl")).unwrap();
        let tried: Vec<u32> = cases
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter_map(|v| v["args"][0].as_str().and_then(|s| s.chars().next()))
            .map(|c| c as u32)
            .collect();
        for c in [0x2ff, 0x300, 0x36f, 0x370] {
            assert!(tried.contains(&c), "{c:#x} in {tried:x?}");
        }

        // A panic is a failure, like an exception.
        let o = run(
            &["bridge", orig.to_str().unwrap(), "FirstRune", "--out", "f"],
            tmp.path(),
        );
        assert!(o.status.success(), "{}", text(&o));
        let o = run(&["record", "f", "--cases", "20"], tmp.path());
        assert!(text(&o).contains("1 failed"), "{}", text(&o));

        // Structs, a pointer parameter and methods, all from one file.
        let orig = repo().join("examples/originals/tally.go");
        let o = run(
            &["bridge", orig.to_str().unwrap(), "--all", "--out", "t"],
            tmp.path(),
        );
        assert!(o.status.success(), "{}", text(&o));
        for s in [
            "fn mid(a: &Point, b: &Point) -> Point",
            "fn shift(p: &mut Point, dx: i64) -> Result<(), String>",
            "fn tally_bump(tally: &mut Tally, times: i64) -> i64",
            "fn tally_peek(tally: &Tally) -> i64",
        ] {
            assert!(text(&o).contains(s), "{}", text(&o));
        }
        let o = run(&["record", "t", "--cases", "60"], tmp.path());
        assert!(o.status.success(), "{}", text(&o));
        let lib = tmp.path().join("t/src/lib.rs");
        let port = std::fs::read_to_string(&lib).unwrap();
        let filled = port
            .replace(
                &format!("    todo!(\"port shift from {}\")", orig.display()),
                "    if dx < 0 {\n        return Err(String::from(\"negative\"));\n    }\n    p.x = p.x.wrapping_add(dx);\n    Ok(())",
            )
            .replace(
                &format!("    todo!(\"port tally_bump from {}\")", orig.display()),
                "    tally.count = tally.count.wrapping_add(tally.step.wrapping_mul(times));\n    tally.count",
            );
        assert_ne!(filled, port, "{port}");
        std::fs::write(&lib, &filled).unwrap();
        for unit in ["shift", "tally_bump"] {
            let o = run(
                &["diff", "t", "--unit", unit, "--runner", "preview"],
                tmp.path(),
            );
            assert!(o.status.success(), "{}", text(&o));
        }
        // A port that leaves the pointer's struct alone is caught after the call.
        std::fs::write(&lib, filled.replace("p.x = p.x.wrapping_add(dx);", "")).unwrap();
        let o = run(
            &["diff", "t", "--unit", "shift", "--runner", "preview"],
            tmp.path(),
        );
        assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    } else {
        eprintln!("skipped the Go half: needs go and rustc");
    }
}

#[test]
fn bridge_all_ports_every_function_it_can() {
    let tmp = tempfile::tempdir().unwrap();
    let orig = repo().join("examples/originals/geometry.py");
    let o = run(
        &["bridge", orig.to_str().unwrap(), "--all", "--out", "g"],
        tmp.path(),
    );
    assert!(o.status.success(), "{}", text(&o));
    let t = text(&o);
    assert!(t.contains("Bridged 3 of 4 functions"), "{t}");
    // The list it appends to is inferred `&mut`, so its final value is compared.
    assert!(
        t.contains("fn push_sorted(xs: &mut Vec<i64>, x: i64)"),
        "{t}"
    );
    assert!(t.contains("skipped  first_upper"), "{t}");
    let port = std::fs::read_to_string(tmp.path().join("g/src/lib.rs")).unwrap();
    for name in ["fn midpoint", "fn parse_pair", "fn push_sorted"] {
        assert!(port.contains(name), "{port}");
    }
    // Joining the same project again adds nothing new.
    let o = run(
        &["bridge", orig.to_str().unwrap(), "--all", "--into", "g"],
        tmp.path(),
    );
    assert!(text(&o).contains("already a unit"), "{}", text(&o));
    if has("python3") {
        let o = run(&["record", "g", "--cases", "20"], tmp.path());
        assert!(o.status.success(), "{}", text(&o));
        assert!(text(&o).contains("== push_sorted"), "{}", text(&o));
    }

    // An untyped file, with one signature given.
    if has("python3") {
        std::fs::write(
            tmp.path().join("untyped.py"),
            "def double(x):\n    return 2 * x\n\ndef halve(x):\n    return x // 2\n",
        )
        .unwrap();
        let o = run(
            &[
                "bridge",
                "untyped.py",
                "--all",
                "--out",
                "u",
                "--sig",
                "fn double(x: i32) -> i64",
            ],
            tmp.path(),
        );
        assert!(o.status.success(), "{}", text(&o));
        assert!(
            text(&o).contains("ported   fn double(x: i32) -> i64"),
            "{}",
            text(&o)
        );
        assert!(text(&o).contains("skipped  halve"), "{}", text(&o));
        let o = run(
            &[
                "bridge",
                "untyped.py",
                "--all",
                "--out",
                "v",
                "--sig",
                "fn tripple(x: i32) -> i64",
            ],
            tmp.path(),
        );
        assert!(!o.status.success());
        assert!(text(&o).contains("double, halve"), "{}", text(&o));
    }
}

#[test]
fn methods_round_trip() {
    let tmp = tempfile::tempdir().unwrap();
    if has("rustc") {
        let orig = repo().join("examples/originals/stack.rs");
        let o = run(
            &["bridge", orig.to_str().unwrap(), "Stack.push", "--out", "s"],
            tmp.path(),
        );
        assert!(o.status.success(), "{}", text(&o));
        assert!(
            text(&o).contains("fn stack_push(stack: &mut Stack, x: i32) -> bool"),
            "{}",
            text(&o)
        );
        // The method's body is the port's start, with `self` renamed; the struct's fields are
        // private, which the original's harness reaches as a child module.
        let port = std::fs::read_to_string(tmp.path().join("s/src/lib.rs")).unwrap();
        assert!(port.contains("stack.items.push(x);"), "{port}");
        let o = run(&["record", "s", "--cases", "40"], tmp.path());
        assert!(o.status.success(), "{}", text(&o));
        let o = run(&["diff", "s", "--runner", "preview"], tmp.path());
        assert!(o.status.success(), "{}", text(&o));
        // A port that forgets to push is caught through the receiver's value after the call.
        let lib = tmp.path().join("s/src/lib.rs");
        let broken = std::fs::read_to_string(&lib)
            .unwrap()
            .replace("stack.items.push(x);", "let _ = x;");
        std::fs::write(&lib, broken).unwrap();
        let o = run(&["diff", "s", "--runner", "preview"], tmp.path());
        assert_eq!(o.status.code(), Some(1), "{}", text(&o));
        // An associated const the method uses comes along as a top-level one.
        let o = run(
            &[
                "bridge",
                orig.to_str().unwrap(),
                "Stack.new_limit",
                "--into",
                "s",
            ],
            tmp.path(),
        );
        assert!(o.status.success(), "{}", text(&o));
        let port = std::fs::read_to_string(&lib).unwrap();
        assert!(port.contains("const STACK_MAX: usize = 8;"), "{port}");
        assert!(port.contains("limit.min(STACK_MAX)"), "{port}");
        let o = run(
            &["record", "s", "--unit", "stack_new_limit", "--cases", "40"],
            tmp.path(),
        );
        assert!(o.status.success(), "{}", text(&o));
        let o = run(
            &[
                "diff",
                "s",
                "--unit",
                "stack_new_limit",
                "--runner",
                "preview",
            ],
            tmp.path(),
        );
        assert!(o.status.success(), "{}", text(&o));
    }
    if has("python3") {
        let orig = repo().join("examples/originals/counter.py");
        let o = run(
            &["bridge", orig.to_str().unwrap(), "--all", "--out", "c"],
            tmp.path(),
        );
        assert!(o.status.success(), "{}", text(&o));
        assert!(
            text(&o).contains("fn counter_bump(counter: &mut Counter, times: i64) -> i64"),
            "{}",
            text(&o)
        );
        let o = run(&["record", "c", "--cases", "200"], tmp.path());
        assert!(o.status.success(), "{}", text(&o));
        let cases =
            std::fs::read_to_string(tmp.path().join("c/.rattle-anything/cases.jsonl")).unwrap();
        // The receiver's value after the call is recorded: bump returns the new count, and
        // some call changes it.
        let mut changed = false;
        for line in cases.lines() {
            let v: serde_json::Value = serde_json::from_str(line).unwrap();
            if let Some(ok) = v["expect"].get("ok") {
                assert_eq!(ok[0], ok[1]["count"], "{line}");
                changed |= ok[1]["count"] != v["args"][0]["count"];
            }
        }
        assert!(changed, "{cases}");
    }
    if has("node") {
        let orig = repo().join("examples/originals/boxes.ts");
        let o = run(
            &["bridge", orig.to_str().unwrap(), "Box.grow", "--out", "b"],
            tmp.path(),
        );
        assert!(o.status.success(), "{}", text(&o));
        let o = run(&["record", "b", "--cases", "30"], tmp.path());
        assert!(o.status.success(), "{}", text(&o));
    }
}

#[test]
fn enums_round_trip() {
    let tmp = tempfile::tempdir().unwrap();
    if has("rustc") {
        let orig = repo().join("examples/originals/shape.rs");
        let o = run(
            &["bridge", orig.to_str().unwrap(), "--all", "--out", "s"],
            tmp.path(),
        );
        assert!(o.status.success(), "{}", text(&o));
        let port = std::fs::read_to_string(tmp.path().join("s/src/lib.rs")).unwrap();
        assert!(
            port.contains(
                "pub enum Shape {\n    Empty,\n    Circle(u32),\n    Rect { w: u32, h: u32 },\n}"
            ),
            "{port}"
        );
        let o = run(&["record", "s", "--cases", "60"], tmp.path());
        assert!(o.status.success(), "{}", text(&o));
        let o = run(&["diff", "s", "--runner", "preview"], tmp.path());
        assert!(o.status.success(), "{}", text(&o));
        // A port that mixes up two variants is caught.
        let lib = tmp.path().join("s/src/lib.rs");
        let broken = std::fs::read_to_string(&lib)
            .unwrap()
            .replace("Shape::Empty => 0,", "Shape::Empty => 1,");
        std::fs::write(&lib, broken).unwrap();
        let o = run(
            &["diff", "s", "--runner", "preview", "--unit", "area"],
            tmp.path(),
        );
        assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    }
    if has("python3") {
        let orig = repo().join("examples/originals/light.py");
        let o = run(
            &["bridge", orig.to_str().unwrap(), "next_light", "--out", "l"],
            tmp.path(),
        );
        assert!(o.status.success(), "{}", text(&o));
        let o = run(&["record", "l"], tmp.path());
        assert!(o.status.success(), "{}", text(&o));
        // Three lights and two flags: the recording holds every input there is.
        let cases =
            std::fs::read_to_string(tmp.path().join("l/.rattle-anything/cases.jsonl")).unwrap();
        assert_eq!(cases.lines().count(), 6, "{cases}");
        assert!(
            cases.contains(r#""args":["RED",false],"expect":{"ok":"GREEN"}"#),
            "{cases}"
        );
    }
    if has("node") {
        let orig = repo().join("examples/originals/route.ts");
        let o = run(
            &["bridge", orig.to_str().unwrap(), "turn", "--out", "r"],
            tmp.path(),
        );
        assert!(o.status.success(), "{}", text(&o));
        let o = run(&["record", "r"], tmp.path());
        assert!(o.status.success(), "{}", text(&o));
        let cases =
            std::fs::read_to_string(tmp.path().join("r/.rattle-anything/cases.jsonl")).unwrap();
        assert!(
            cases.contains(r#""args":["Down","Fast"],"expect":{"ok":["UpLeft",20]}"#),
            "{cases}"
        );
    }
}

/// A port of a generic function is generic too, and a type stands in for it in the cases. One that
/// takes trait objects is generic over the trait, while the original gets real objects.
#[test]
fn generic_functions_and_trait_objects_round_trip() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let ok = |args: &[&str]| {
        let o = run(args, dir);
        assert!(o.status.success(), "{args:?}: {}", text(&o));
        text(&o)
    };
    let write = |name: &str, body: &str| std::fs::write(dir.join(name), body).unwrap();
    if has("rustc") {
        let orig = repo().join("examples/originals/any_type.rs");
        let orig = orig.to_str().unwrap();
        // At L0, the port is the original, but for the trait objects.
        ok(&["bridge", orig, "--all", "--out", "r"]);
        let port = std::fs::read_to_string(dir.join("r/src/lib.rs")).unwrap();
        for part in [
            "pub fn position<T: PartialEq>(items: &[T], wanted: &T) -> Option<usize>",
            "pub fn count_larger<S: Shape>(shapes: &[S], than: &S) -> usize",
            "            AnyShape::Rect(it) => it.area(),",
        ] {
            assert!(port.contains(part), "{part}\n{port}");
        }
        ok(&["record", "r", "--cases", "60"]);
        ok(&["diff", "r", "--runner", "preview"]);
        // The original tells a square from a rectangle, and so do the cases.
        let broken = port.replace(
            "self.w as u32 * self.h as u32",
            "self.w as u32 + self.h as u32",
        );
        assert_ne!(port, broken);
        std::fs::write(dir.join("r/src/lib.rs"), broken).unwrap();
        let o = run(&["diff", "r", "--runner", "preview"], dir);
        assert_eq!(o.status.code(), Some(1), "{}", text(&o));
        // The type that stands in can be another.
        let said = ok(&[
            "bridge",
            orig,
            "largest",
            "--out",
            "o",
            "--types",
            "type T = (i8, String)",
        ]);
        assert!(said.contains("`T` is `(i8, String)`"), "{said}");
        ok(&["record", "o", "--cases", "60"]);
        ok(&["diff", "o", "--runner", "preview"]);
        // A mutable object can't be bridged, and it says so.
        write(
            "m.rs",
            "pub trait Pen { fn up(&mut self); }\npub struct Ink { n: u8 }\nimpl Pen for Ink { fn up(&mut self) {} }\n\
             pub fn lift(pen: &mut dyn Pen) -> u8 { pen.up(); 1 }\n",
        );
        let o = run(&["bridge", "m.rs", "lift", "--out", "m"], dir);
        assert!(
            !o.status.success() && text(&o).contains("`&mut dyn Pen`"),
            "{}",
            text(&o)
        );
    }
    if has("python3") {
        write(
            "shapes.py",
            "from abc import ABC, abstractmethod\nfrom dataclasses import dataclass\n\n\
             class Shape(ABC):\n    @abstractmethod\n    def area(self) -> int: ...\n\n\
             @dataclass\nclass Square(Shape):\n    side: int\n\n    def area(self) -> int:\n        return min(max(self.side, 0), 1000)\n\n\
             @dataclass\nclass Rect(Shape):\n    w: int\n    h: int\n\n    def area(self) -> int:\n        return min(max(self.w, 0), 1000) + (self.h == 1)\n\n\
             def larger(a: Shape, b: Shape) -> bool:\n    return a.area() > b.area()\n",
        );
        ok(&["bridge", "shapes.py", "larger", "--out", "p"]);
        let port = std::fs::read_to_string(dir.join("p/src/lib.rs")).unwrap();
        assert!(
            port.contains("todo!(\"port Square.area from the original\")"),
            "{port}"
        );
        // The original's own objects: a plain tuple has no `area`.
        let said = ok(&["record", "p", "--cases", "60"]);
        assert!(said.contains("60 returned a value, 0 failed"), "{said}");
        if has("rustc") {
            let port = port
                .replace(
                    "todo!(\"port Square.area from the original\")",
                    "self.side.clamp(0, 1000)",
                )
                .replace(
                    "todo!(\"port Rect.area from the original\")",
                    "self.w.clamp(0, 1000) + (self.h == 1) as i64",
                )
                .replace(
                    "todo!(\"port larger from ../shapes.py\")",
                    "a.area() > b.area()",
                );
            assert!(!port.contains("todo!"), "{port}");
            std::fs::write(dir.join("p/src/lib.rs"), port).unwrap();
            ok(&["diff", "p", "--runner", "preview"]);
        }
    }
    if has("node") {
        write(
            "shapes.ts",
            "export interface Shape { area(): number; }\n\
             export class Square implements Shape {\n  side: number;\n  constructor(side: number) { this.side = side; }\n  area(): number { return this.side * 2; }\n}\n\
             export function twice(s: Shape): number { return s.area(); }\n\
             export function indexOf<T>(xs: T[], y: T): number { return xs.indexOf(y); }\n",
        );
        for f in ["twice", "indexOf"] {
            ok(&["bridge", "shapes.ts", f, "--out", f]);
            let said = ok(&["record", f, "--cases", "40"]);
            assert!(said.contains("40 returned a value, 0 failed"), "{said}");
        }
    }
    if has("go") {
        write(
            "g.go",
            "package g\n\nimport \"cmp\"\n\ntype Shape interface{ Area() int }\n\nfunc Total(s []Shape) int { return len(s) }\n\n\
             func Larger[T cmp.Ordered](a, b T) T {\n\tif b > a {\n\t\treturn b\n\t}\n\treturn a\n}\n",
        );
        let said = ok(&[
            "bridge",
            "g.go",
            "Larger",
            "--out",
            "g",
            "--types",
            "type T = String",
        ]);
        assert!(
            said.contains("fn larger<T: Ord + Clone>(a: &T, b: &T) -> T"),
            "{said}"
        );
        ok(&["record", "g", "--cases", "40"]);
        let o = run(&["bridge", "g.go", "Total", "--out", "t"], dir);
        assert!(
            !o.status.success() && text(&o).contains("`Shape` is a Go interface"),
            "{}",
            text(&o)
        );
    }
}

#[test]
fn install_script_installs_a_checked_release() {
    let target = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => "x86_64-unknown-linux-musl",
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("macos", "x86_64") => "x86_64-apple-darwin",
        _ => {
            eprintln!("skipped: no release binary for this platform");
            return;
        }
    };
    if !Path::new("/bin/sh").exists() || !has("curl") || !has("tar") {
        eprintln!("skipped: needs sh, curl and tar");
        return;
    }
    // A releases folder laid out like GitHub's, served to curl as file:// URLs.
    let tmp = tempfile::tempdir().unwrap();
    let version = format!("v{}", env!("CARGO_PKG_VERSION"));
    let name = format!("rattle-anything-{version}-{target}");
    let download = tmp.path().join("releases/download").join(&version);
    std::fs::create_dir_all(download.join(&name)).unwrap();
    std::fs::copy(
        env!("CARGO_BIN_EXE_rattle-anything"),
        download.join(&name).join("rattle-anything"),
    )
    .unwrap();
    let tarball = format!("{name}.tar.gz");
    let tar = Command::new("tar")
        .args(["czf", &tarball, &name])
        .current_dir(&download)
        .status()
        .unwrap();
    assert!(tar.success());
    std::fs::remove_dir_all(download.join(&name)).unwrap();
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(std::fs::read(download.join(&tarball)).unwrap());
    let mut hex = String::new();
    for b in digest {
        hex.push_str(&format!("{b:02x}"));
    }
    let sum_file = download.join(format!("{tarball}.sha256"));
    std::fs::write(&sum_file, format!("{hex}  {tarball}\n")).unwrap();

    // Stand in for GitHub's online attestation service, checking the identity constraints.
    let gh = tmp.path().join("gh");
    std::fs::write(
        &gh,
        format!(
            r#"#!/bin/sh
test "$1 $2" = "auth status" && exit 0
test "$1 $2 $3" = "attestation verify --help" && exit 0
test "$1 $2" = "attestation verify" && test -f "$3" &&
test "$4 $5" = "--repo spenservalerga/Rattle-Anything" &&
test "$6 $7" = "--signer-workflow spenservalerga/Rattle-Anything/.github/workflows/release.yml" &&
test "$8 $9" = "--source-ref refs/tags/{version}" &&
test "${{10}}" = "--deny-self-hosted-runners"
"#
        ),
    )
    .unwrap();
    assert!(
        Command::new("chmod")
            .arg("+x")
            .arg(&gh)
            .status()
            .unwrap()
            .success()
    );
    let install_with = |dir: &Path, require: &str| {
        // As `curl .. | sh` runs it.
        Command::new("sh")
            .stdin(std::fs::File::open(repo().join("install.sh")).unwrap())
            .env("RATTLE_ANYTHING_REQUIRE_PROVENANCE", require)
            .env(
                "PATH",
                format!(
                    "{}:{}",
                    tmp.path().display(),
                    std::env::var("PATH").unwrap()
                ),
            )
            .env(
                "RATTLE_ANYTHING_RELEASES",
                format!("file://{}", tmp.path().join("releases").display()),
            )
            .env("RATTLE_ANYTHING_VERSION", &version)
            .env("RATTLE_ANYTHING_INSTALL_DIR", dir)
            .output()
            .unwrap()
    };
    let install = |dir: &Path| install_with(dir, "");
    let dir = tmp.path().join("bin");
    let out = install_with(&dir, "1");
    assert!(out.status.success(), "{}", text(&out));
    assert!(text(&out).contains("and its build provenance"));
    let v = Command::new(dir.join("rattle-anything"))
        .arg("--version")
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&v.stdout).trim(),
        format!("rattle-anything {}", env!("CARGO_PKG_VERSION"))
    );

    // A signed-in gh that refuses the archive is the last word.
    std::fs::write(
        &gh,
        "#!/bin/sh\ncase \"$*\" in \"auth status\" | *--help) exit 0 ;; esac\nexit 1\n",
    )
    .unwrap();
    let rejected = tmp.path().join("rejected");
    let out = install(&rejected);
    assert!(!out.status.success() && text(&out).contains("provenance verification failed"));
    assert!(!rejected.exists());

    // One that can't check says so, and the checksum still counts.
    for (script, why) in [
        ("#!/bin/sh\ntest \"$1\" = attestation\n", "isn't signed in"),
        ("#!/bin/sh\nexit 1\n", "too old"),
    ] {
        std::fs::write(&gh, script).unwrap();
        let out = install_with(&rejected, "1");
        assert!(!out.status.success(), "{}", text(&out));
        assert!(text(&out).contains("can't check the build provenance"));
        assert!(!rejected.exists());
        let plain = tmp.path().join("plain");
        let out = install(&plain);
        assert!(out.status.success(), "{}", text(&out));
        assert!(text(&out).contains("its SHA-256 only"), "{}", text(&out));
        assert!(text(&out).contains(why), "{}", text(&out));
        std::fs::remove_dir_all(&plain).unwrap();
    }

    // A download that doesn't match its checksum installs nothing.
    std::fs::write(&sum_file, format!("{}  {tarball}\n", "0".repeat(64))).unwrap();
    let other = tmp.path().join("other");
    let out = install(&other);
    assert!(!out.status.success());
    assert!(text(&out).contains("checksum mismatch"), "{}", text(&out));
    assert!(!other.join("rattle-anything").exists());
}

#[test]
fn setup_writes_a_server_that_the_agent_can_start() {
    use std::io::Write;
    let home = tempfile::tempdir().unwrap();
    let setup = |args: &[&str]| {
        let mut c = bin();
        for v in [
            "CLAUDE_CONFIG_DIR",
            "CODEX_HOME",
            "GEMINI_CLI_HOME",
            "XDG_CONFIG_HOME",
        ] {
            c.env_remove(v);
        }
        let o = c
            .arg("setup")
            .args(["--agent", "claude", "--agent", "codex"])
            .args(args)
            .env("HOME", home.path())
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", text(&o));
        text(&o)
    };
    assert!(setup(&["--dry-run"]).contains("nothing is written"));
    assert_eq!(std::fs::read_dir(home.path()).unwrap().count(), 0);
    setup(&[]);

    // Start it as Claude Code would, from the settings.
    let settings = home.path().join(".claude.json");
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
    let entry = &v["mcpServers"]["rattle-anything"];
    let mut server = Command::new(entry["command"].as_str().unwrap())
        .args(
            entry["args"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a.as_str().unwrap()),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(
        server.stdin.take().unwrap(),
        r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{}}}}"#
    )
    .unwrap();
    let out = server.wait_with_output().unwrap();
    let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(reply["result"]["serverInfo"]["name"], "rattle-anything");

    setup(&["--remove"]);
    assert!(
        !std::fs::read_to_string(&settings)
            .unwrap()
            .contains("rattle-anything")
    );
    assert!(!home.path().join(".codex/skills/rattle-anything").exists());
}

#[test]
fn an_installed_toolchain_is_found_and_rattle_home_comes_first() {
    let tmp = tempfile::tempdir().unwrap();
    let lock = std::fs::read_to_string(repo().join("toolchain/rattle.lock")).unwrap();
    let commit = lock
        .lines()
        .find_map(|l| l.strip_prefix("commit="))
        .unwrap();
    let data = tmp.path().join("data");
    let installed = data.join("rattle-anything/toolchain").join(&commit[..12]);
    let bridge = |out: &str, home: Option<&Path>| {
        let mut c = bin();
        c.args([
            "bridge",
            "--sig",
            "fn f(x: u8) -> u8",
            "--original-cmd",
            "true",
        ])
        .args(["--out", out, "f"])
        .env("XDG_DATA_HOME", &data)
        .env_remove("RATTLE_HOME")
        .current_dir(tmp.path());
        if let Some(h) = home {
            c.env("RATTLE_HOME", h);
        }
        let o = c.output().unwrap();
        assert!(o.status.success(), "{}", text(&o));
        let module = std::fs::read_to_string(tmp.path().join(out).join("MODULE.bazel")).unwrap();
        (text(&o), module)
    };
    let (said, module) = bridge("before", None);
    assert!(said.contains("toolchain install"), "{said}");
    assert!(module.contains("/path/to/rattle"), "{module}");
    // A folder without a compiler isn't an installed toolchain.
    std::fs::create_dir_all(installed.join("rattle/build")).unwrap();
    assert!(bridge("empty", None).1.contains("/path/to/rattle"));
    std::fs::write(installed.join("rattle/build/rattle"), "").unwrap();
    let (said, module) = bridge("after", None);
    assert!(!said.contains("toolchain install"), "{said}");
    assert!(module.contains(installed.to_str().unwrap()), "{module}");
    let other = tmp.path().join("other");
    std::fs::create_dir(&other).unwrap();
    let (_, module) = bridge("chosen", Some(&other));
    assert!(module.contains(other.to_str().unwrap()), "{module}");
    // An empty file isn't the compiler, and the check says so.
    let o = bin()
        .args(["toolchain", "status"])
        .env("XDG_DATA_HOME", &data)
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(
        text(&o).contains("isn't the expected compiler"),
        "{}",
        text(&o)
    );
}

/// With a stand-in for the compiler, so it runs without Rattle. tests/writing.sh uses the real one.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn build_and_run_start_the_compiler_without_proofs() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("rattle-home");
    std::fs::create_dir_all(home.join("rattle/build")).unwrap();
    std::fs::create_dir_all(home.join("rattle/library/core/src")).unwrap();
    std::fs::write(home.join("rattle/library/core/src/lib.rt"), "").unwrap();
    // It notes its arguments and makes a program that prints its own, or fails on `broken`.
    let compiler = home.join("rattle/build/rattle");
    std::fs::write(
        &compiler,
        r#"#!/bin/sh
echo "$@" > "$RATTLE_HOME/arguments"
echo "from the compiler"
while [ "$1" != --output ]; do shift; done
printf '#!/bin/sh\necho "$@"\nexit 3\n' > "$2"
chmod +x "$2"
case "$*" in *broken*) exit 1;; esac
"#,
    )
    .unwrap();
    std::fs::set_permissions(&compiler, std::fs::Permissions::from_mode(0o755)).unwrap();
    let dir = tmp.path().join("work");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("hello.rs"), "fn main() {}").unwrap();
    std::fs::write(dir.join("broken.rs"), "fn main() {").unwrap();
    let call = |args: &[&str]| {
        bin()
            .args(args)
            .current_dir(&dir)
            .env("RATTLE_HOME", &home)
            .env_remove("RATTLE_COMPILER")
            .env("RATTLE_ANYTHING_CACHE", tmp.path().join("cache"))
            .output()
            .unwrap()
    };
    let arguments = || std::fs::read_to_string(home.join("arguments")).unwrap();
    let files = || {
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names.join(" ")
    };

    // The program's flags are its own, even those that `run` has too, and so is its exit status.
    let o = call(&["run", "hello.rs", "--release", "--json", "a b"]);
    assert_eq!(o.status.code(), Some(3), "{}", text(&o));
    assert_eq!(
        String::from_utf8_lossy(&o.stdout),
        "--release --json a b\n",
        "only the program writes to standard output"
    );
    assert!(
        arguments().starts_with("build --unproved "),
        "{}",
        arguments()
    );
    assert!(!arguments().contains("-O3"), "{}", arguments());
    assert_eq!(files(), "broken.rs hello.rs");
    assert_eq!(
        call(&["run", "--release", "hello.rs"]).status.code(),
        Some(3)
    );
    assert!(arguments().contains("-O3"), "{}", arguments());

    let o = call(&["build", "hello.rs"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("No proof was checked"), "{}", text(&o));
    assert_eq!(files(), "broken.rs hello hello.rs");
    // The stand-in's program is a script, so it isn't one that `build` may replace.
    let o = call(&["build", "hello.rs"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert!(text(&o).contains("isn't a program"), "{}", text(&o));
    let o = call(&["build", "broken.rs"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert_eq!(
        files(),
        "broken.rs hello hello.rs",
        "nothing half-built stays"
    );

    let o = call(&["toolchain", "path"]);
    assert_eq!(
        String::from_utf8_lossy(&o.stdout),
        format!("{}\n", home.display())
    );
    let o = bin()
        .args(["run", "hello.rs"])
        .current_dir(&dir)
        .env_remove("RATTLE_HOME")
        .env_remove("RATTLE_COMPILER")
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o).contains("toolchain install"), "{}", text(&o));
}

/// Bridges a function of `source`, and gives what `bugs` says of it.
fn bugs_of(file: &str, source: &str, function: &str) -> (Value, String) {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join(file), source).unwrap();
    let o = run(&["bridge", file, function, "--out", "p"], tmp.path());
    assert!(o.status.success(), "{}", text(&o));
    let o = run(&["bugs", "p"], tmp.path());
    assert!(o.status.success(), "{}", text(&o));
    let said = text(&o);
    let o = run(&["bugs", "p", "--json"], tmp.path());
    let json = serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("{e}: {}", text(&o)));
    (json, said)
}

/// Each problem's kind, line and input.
fn kinds(json: &Value) -> Vec<(String, u64, String)> {
    json["result"]["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["kind"].as_str().unwrap().to_string(),
                p["line"].as_u64().unwrap_or(0),
                p["call"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

fn found(kind: &str, line: u64, call: &str) -> (String, u64, String) {
    (kind.into(), line, call.into())
}

#[test]
fn bugs_in_c_that_no_answer_shows() {
    if !has("cc") {
        return;
    }
    let source = std::fs::read_to_string(repo().join("examples/originals/average.c")).unwrap();
    let (json, said) = bugs_of("average.c", &source, "average");
    let kinds = kinds(&json);
    assert_eq!(kinds.len(), 2, "{said}");
    assert_eq!(kinds[0], found("undefined", 6, "average([])"), "{said}");
    assert_eq!((kinds[1].0.as_str(), kinds[1].1), ("wraps", 5), "{said}");
    assert!(
        said.contains("In C, what is undefined can change"),
        "{said}"
    );

    // One past the end, where the answer is only luck.
    let past = "#include <stddef.h>\nint first(const int *xs, size_t n) {\n    return xs[0];\n}\n";
    let (json, said) = bugs_of("first.c", past, "first");
    assert_eq!(
        self::kinds(&json),
        [found("memory", 3, "first([])")],
        "{said}"
    );

    let fine = "int third(int a) { return a / 3; }\n";
    let (json, said) = bugs_of("third.c", fine, "third");
    assert!(self::kinds(&json).is_empty(), "{said}");
}

#[test]
fn bugs_in_go_that_no_answer_shows() {
    if !has("go") {
        return;
    }
    let total = "package shop\n\nfunc Total(xs []int32) int32 {\n\tvar t int32\n\tfor i := range xs {\n\t\tt += xs[i]\n\t}\n\treturn t\n}\n";
    let (json, said) = bugs_of("total.go", total, "Total");
    let kinds = kinds(&json);
    assert_eq!(kinds.len(), 1, "{said}");
    assert_eq!((kinds[0].0.as_str(), kinds[0].1), ("wraps", 6), "{said}");
    assert!(said.contains("as int32"), "{said}");

    // Only the largest number does it, in a list.
    let next =
        "package shop\n\nfunc Next(xs []int32) {\n\tfor i := range xs {\n\t\txs[i]++\n\t}\n}\n";
    let (json, said) = bugs_of("next.go", next, "Next");
    assert_eq!(
        self::kinds(&json),
        [found("wraps", 5, "next([2147483647])")],
        "{said}"
    );

    // A panic of its own, and arithmetic that means to wrap around, over two lines.
    let pick = "package shop\n\nfunc Pick(k uint8) uint8 {\n\tif k == 9 {\n\t\tpanic(\"nine\")\n\t}\n\treturn (k + 1) *\n\t\t2\n}\n";
    let (json, said) = bugs_of("pick.go", pick, "Pick");
    let kinds = self::kinds(&json);
    assert_eq!(kinds[0], found("refuses", 5, "pick(9)"), "{said}");
    assert!(
        kinds[1..].iter().all(|k| k.0 == "may-wrap" && k.1 == 7),
        "{said}"
    );
}

/// Each of these goes wrong only past a word, a number in digits and a sign, where no random input gets.
#[test]
fn bugs_behind_a_few_checks() {
    let echo = std::fs::read_to_string(repo().join("examples/originals/echo.c")).unwrap();
    let python = r#"def total(s: str) -> int:
    """Adds up `sum:1,2;`."""
    if not s.startswith("sum:"):
        return -1
    n = 0
    for part in s[4:].split(";")[0].split(","):
        n += int(part) if part.isdigit() and part.isascii() else 0
    if n > 1000:
        raise RuntimeError("too large")
    return n
"#;
    let typescript = r#"enum Sign { Plus, Minus }
export function total(s: string): number {
  if (!s.startsWith("sum:")) return -1;
  let n: number = Sign.Plus;
  for (const part of s.slice(4).split(",")) {
    n += /^[0-9]{1,6}$/.test(part) ? Number(part) : 0;
  }
  if (n > 1000) throw new Error("too large");
  return n;
}
"#;
    let go = r#"package sum

import "bytes"

func Total(s []byte) int32 {
	if !bytes.HasPrefix(s, []byte("sum:")) {
		return -1
	}
	var n int32
	for _, c := range s[4:] {
		if c < '0' || c > '9' {
			break
		}
		n = n*10 + int32(c-'0')
	}
	if n > 1000 {
		panic("too large")
	}
	return n
}
"#;
    let rust = r#"pub fn total(s: &[u8]) -> i32 {
    if !s.starts_with(b"sum:") {
        return -1;
    }
    let mut n = 0i32;
    for &c in &s[4..] {
        match c {
            b'0'..=b'9' => n = n.saturating_mul(10).saturating_add((c - b'0') as i32),
            _ => break,
        }
    }
    if n > 1000 {
        panic!("too large");
    }
    n
}
"#;
    let look = |(tool, file, source, function, kind, line): (&str, &str, &str, &str, &str, u64)| {
        if !has(tool) {
            return;
        }
        let (json, said) = bugs_of(file, source, function);
        assert!(
            kinds(&json).iter().any(|k| k.0 == kind && k.1 == line),
            "{file}: {said}"
        );
        assert!(said.contains("reach every line"), "{file}: {said}");
        assert_eq!(json["result"]["not_reached"], json!([]), "{file}");
        if tool == "cc" {
            assert!(said.contains("(`msg` is \"ECHO "), "{said}");
        }
    };
    std::thread::scope(|s| {
        for case in [
            ("cc", "echo.c", echo.as_str(), "echo", "memory", 16),
            ("python3", "sum.py", python, "total", "refuses", 9),
            ("node", "sum.ts", typescript, "total", "refuses", 8),
            ("go", "sum.go", go, "Total", "refuses", 17),
            ("rustc", "sum.rs", rust, "total", "refuses", 13),
        ] {
            s.spawn(move || look(case));
        }
    });
}

#[test]
fn a_recording_reaches_past_the_first_checks() {
    if !has("python3") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let source = r#"def level(s: str, n: int) -> int:
    if not s.startswith("level "):
        return 0
    if len(s) == 9:
        if n == 0:
            return 7
        return 8
    if n > 5 and n < 5:
        return 9
    return 1
"#;
    std::fs::write(tmp.path().join("level.py"), source).unwrap();
    let o = run(&["bridge", "level.py", "level", "--out", "p"], tmp.path());
    assert!(o.status.success(), "{}", text(&o));
    let count = |line: &str| {
        let cases = std::fs::read_to_string(tmp.path().join("p/.rattle-anything/cases.jsonl"));
        let cases = cases.unwrap();
        cases.lines().filter(|l| l.contains(line)).count()
    };
    let o = run(&["record", "p", "--no-search"], tmp.path());
    assert!(!text(&o).contains("The inputs reach"), "{}", text(&o));
    let all = count("args");
    let o = run(&["record", "p"], tmp.path());
    assert!(o.status.success(), "{}", text(&o));
    // The same number of inputs, of which some get there, and the line that none can is named.
    assert_eq!(count("args"), all);
    assert!(count(r#""ok":7"#) > 0 && count(r#""ok":8"#) > 0);
    assert!(
        text(&o).contains("Not reached:\n\n- line 9: `return 9`"),
        "{}",
        text(&o)
    );
}

#[test]
fn bugs_against_a_second_implementation() {
    if !has("cc") || !has("python3") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    // The average of two numbers, where only the first rounds up a half.
    let first = "int half(int a, int b) { return (int)(((long long)a + b + 1) >> 1); }\n";
    let second = "def half(a: int, b: int) -> int:\n    return (a + b) // 2\n\ndef right(a: int, b: int) -> int:\n    return (a + b + 1) // 2\n\ndef strict(a: int, b: int) -> int:\n    if a > 5:\n        raise ValueError(a)\n    return right(a, b)\n";
    std::fs::write(tmp.path().join("half.c"), first).unwrap();
    std::fs::write(tmp.path().join("half.py"), second).unwrap();
    let o = run(&["bridge", "half.c", "half", "--out", "p"], tmp.path());
    assert!(o.status.success(), "{}", text(&o));
    let against = |with: &str| run(&["bugs", "p", "--against", with], tmp.path());
    let said = text(&against("half.py"));
    assert!(
        said.contains("The second implementation answers something else"),
        "{said}"
    );
    assert!(said.contains("- `half(0, 1)` = `1`"), "{said}");
    assert!(said.contains("- the second one gives 0"), "{said}");
    let said = text(&against("half.py:right"));
    assert!(said.contains("Nothing went wrong"), "{said}");
    let said = text(&against("half.py:strict"));
    assert!(said.contains("- `half(6, 0)` = `3`"), "{said}");
    assert!(said.contains("ValueError"), "{said}");
    let o = against("none.py");
    assert!(!o.status.success() && text(&o).contains("is missing"));
}

#[test]
fn bugs_in_python_typescript_and_rust() {
    if has("python3") {
        let average = "def average(xs: list[int]) -> int:\n    return sum(xs) // len(xs)\n";
        let (json, said) = bugs_of("average.py", average, "average");
        let kinds = kinds(&json);
        assert!(
            kinds.contains(&found("crashes", 2, "average([])")),
            "{said}"
        );

        let refuses = "def draw(n: int) -> int:\n    if n < 0:\n        raise ValueError('negative')\n    return 1\n";
        let (json, said) = bugs_of("draw.py", refuses, "draw");
        assert_eq!(
            self::kinds(&json),
            [found("refuses", 3, "draw(-1)")],
            "{said}"
        );

        // An answer that depends on what was asked before, and an argument that another name changes.
        let odd = "last = 0\n\ndef step(x: int) -> int:\n    global last\n    last, was = x, last\n    return was % 7\n\ndef take(xs: list[int]) -> int:\n    ys = xs\n    while ys:\n        ys.pop()\n    return 0\n";
        let (json, said) = bugs_of("odd.py", odd, "step");
        assert_eq!(self::kinds(&json)[0].0, "unsteady", "{said}");
        let (json, said) = bugs_of("odd.py", odd, "take");
        assert_eq!(self::kinds(&json)[0].0, "changes", "{said}");
        assert!(said.contains("- `xs`"), "{said}");
    }
    if has("node") {
        let at =
            "export function at(xs: number[], i: number): number {\n  return xs[i].valueOf();\n}\n";
        let (json, said) = bugs_of("at.ts", at, "at");
        let kinds = kinds(&json);
        assert!(kinds.contains(&found("crashes", 2, "at([], 0)")), "{said}");
    }
    if has("rustc") {
        let half = "pub fn half(a: u32) -> u32 {\n    assert!(a % 2 == 0);\n    a / 2\n}\n";
        let (json, said) = bugs_of("half.rs", half, "half");
        assert_eq!(kinds(&json), [found("refuses", 2, "half(1)")], "{said}");
    }
}

#[test]
fn an_endless_original_is_reported_and_not_waited_for() {
    if !has("python3") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(
        tmp.path().join("down.py"),
        "def down(n: int) -> int:\n    while n != 0:\n        n -= 1 if n < 100 else n\n    return n\n",
    )
    .unwrap();
    let o = run(&["bridge", "down.py", "down", "--out", "p"], tmp.path());
    assert!(o.status.success(), "{}", text(&o));
    let start = std::time::Instant::now();
    let o = run(&["bugs", "p", "--cases", "60"], tmp.path());
    assert!(
        text(&o).contains("It gives no answer in time"),
        "{}",
        text(&o)
    );
    assert!(
        text(&o).contains("more, since 20 got no answer"),
        "{}",
        text(&o)
    );
    assert!(start.elapsed().as_secs() < 90);
}

#[test]
fn a_review_shows_where_the_original_goes_wrong() {
    if !has("python3") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(
        tmp.path().join("average.py"),
        "def average(xs: list[int]) -> int:\n    return sum(xs) // len(xs)\n",
    )
    .unwrap();
    for args in [
        &[
            "bridge",
            "average.py",
            "average",
            "--level",
            "total",
            "--out",
            "p",
        ][..],
        &["record", "p"][..],
    ] {
        let o = run(args, tmp.path());
        assert!(o.status.success(), "{}", text(&o));
    }
    let o = run(&["contract", "review", "p"], tmp.path());
    assert!(
        text(&o).contains(
            "- It crashes: `average([])` stops with: ZeroDivisionError: integer division or modulo by zero \
             (average.py:2). The port's contract takes that input."
        ),
        "{}",
        text(&o)
    );
}

/// A port whose version 1 was kept, as `improve` writes it. Only Rattle can keep one, and these tests run without it.
fn first_version(port: &Path) {
    let manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(port.join("rattle-anything.json")).unwrap())
            .unwrap();
    for name in ["src", "proofs"] {
        copy_dir(&port.join(name), &port.join("versions/1").join(name));
    }
    std::fs::copy(
        port.join("BUILD.bazel"),
        port.join("versions/1/BUILD.bazel"),
    )
    .unwrap();
    let first = serde_json::json!({
        "number": 1, "kept": true, "note": "the first", "cases": true, "at": [3, 4],
        "seconds": 1e-6, "contract": manifest["lock"]["hash"],
    });
    std::fs::write(port.join("versions/log.jsonl"), format!("{first}\n")).unwrap();
}

#[test]
fn improve_keeps_nothing_that_rattle_has_not_proved() {
    if !has("rustc") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let port = example(tmp.path());
    let source = port.join("src/lib.rt");
    let proved = std::fs::read_to_string(&source).unwrap();

    // The port is right, but the preview checks no proof, so it can't be version 1.
    let o = run(
        &["improve", ".", "--at", "[3, 4]", "--runner", "preview"],
        &port,
    );
    assert!(!o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("nothing to start from"), "{}", text(&o));
    assert!(!port.join("versions").exists());

    first_version(&port);
    let o = run(
        &["improve", ".", "--runner", "preview", "--note", "x"],
        &port,
    );
    assert!(text(&o).contains("still version 1"), "{}", text(&o));

    // One that is right goes back all the same, and one that is wrong is told apart from it.
    std::fs::write(&source, format!("{proved}\n// Another one.\n")).unwrap();
    let o = run(
        &["improve", ".", "--runner", "preview", "--note", "another"],
        &port,
    );
    assert!(!o.status.success());
    assert!(
        text(&o).contains("every test passes, but Rattle"),
        "{}",
        text(&o)
    );
    assert_eq!(std::fs::read_to_string(&source).unwrap(), proved);
    let aside = std::fs::read_to_string(port.join("versions/refused/1/src/lib.rt")).unwrap();
    assert!(aside.ends_with("// Another one.\n"));

    // An AI in the loop: it reads what to do, its last line is the note, and it writes a wrong one.
    let command = "cat > brief.txt; sed -i 's/x < y/x > y/' src/lib.rt; echo working; echo the other way round";
    let o = run(
        &["improve", ".", "--runner", "preview", "--with", command],
        &port,
    );
    assert!(!o.status.success());
    let said = text(&o);
    assert!(said.contains("Refused: the other way round"), "{said}");
    assert!(said.contains("other answers than the original"), "{said}");
    assert_eq!(std::fs::read_to_string(&source).unwrap(), proved);
    let brief = std::fs::read_to_string(port.join("brief.txt")).unwrap();
    assert!(
        brief.contains("larger(3, 4)") && brief.contains("another"),
        "{brief}"
    );

    // One that makes the contract easier, and locks it.
    let spec = port.join("specs/Lib.antt");
    let agreed = std::fs::read_to_string(&spec).unwrap();
    let manifest = std::fs::read_to_string(port.join("rattle-anything.json")).unwrap();
    let command = format!(
        "sed -i 's/larger x y = cond (ltb x y) y x/larger x y = x/' specs/Lib.antt; {} contract lock . > /dev/null; echo easier",
        env!("CARGO_BIN_EXE_rattle-anything")
    );
    let o = run(
        &["improve", ".", "--runner", "preview", "--with", &command],
        &port,
    );
    assert!(!o.status.success());
    assert!(text(&o).contains("changes what was agreed"), "{}", text(&o));
    assert_eq!(std::fs::read_to_string(&spec).unwrap(), agreed);
    assert_eq!(
        std::fs::read_to_string(port.join("rattle-anything.json")).unwrap(),
        manifest
    );

    let o = run(&["improve", "."], &port);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("refused 3   easier"), "{}", text(&o));
}

/// `prove` with a scripted writer and a stand-in for Bazel, which "proves" a port whose proofs say `done`.
/// tests/proofs.sh does it with Rattle.
#[cfg(unix)]
#[test]
fn prove_keeps_a_writer_to_the_proofs() {
    if !has("rustc") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let port = example(tmp.path());
    let o = run(&["diff", ".", "--runner", "preview"], &port);
    assert!(o.status.success(), "{}", text(&o));
    let bin_dir = tmp.path().join("bin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    let script = |name: &str, body: &str| {
        use std::os::unix::fs::PermissionsExt;
        let path = bin_dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path.display().to_string()
    };
    script(
        "bazel",
        r#"goal() { echo "error: \`$1\` has goals that its tactic doesn't prove
  --> src/lib.rt:6:1
    goal returns, line 9 : what is asked
found 1 error" >&2; }
if [ "$1" = run ]; then
  if grep -q nonsense proofs/Lib.antt; then echo "error: this is nonsense
  --> proofs/Lib.antt:1:1" >&2; exit 1; fi
  if grep -q -e done -e trick proofs/Lib.antt; then echo "port passes its trial."; exit 0; fi
  goal larger; exit 1
fi
if [ "$2" = //:port ] && ! grep -q done proofs/Lib.antt; then goal larger; exit 1; fi
mkdir -p bazel-bin/harness && cp .rattle-anything/preview/harness bazel-bin/harness/harness
"#,
    );
    let path = format!(
        "{}:{}",
        bin_dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let prove = |args: &[&str]| {
        bin()
            .arg("prove")
            .args(args)
            .env("PATH", &path)
            .current_dir(&port)
            .output()
            .unwrap()
    };
    let read = |p: &str| std::fs::read_to_string(port.join(p)).unwrap();
    let lib = read("proofs/Lib.antt");
    let given = [
        "specs/Lib.antt",
        "src/lib.rt",
        "rattle-anything.json",
        ".rattle-anything/cases.jsonl",
    ];
    let before: Vec<String> = given.iter().map(|p| read(p)).collect();

    // Without a writer it shows what one is told.
    let o = prove(&["."]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    let t = text(&o);
    assert!(
        t.contains("goal returns, line 9") && t.contains("specs.larger x y"),
        "{t}"
    );

    // Everything that isn't the writer's goes back, and a round that ends worse doesn't count.
    let writer = script(
        "writer",
        r#"n=$(cat "$0.n" 2>/dev/null || echo 0); n=$((n+1)); echo $n > "$0.n"; cat > "$0.brief$n"
case $n in
1) for f in specs/Lib.antt src/lib.rt rattle-anything.json .rattle-anything/cases.jsonl; do echo >> $f; done
   mkdir tools; echo 'exit 0' > tools/bazel; echo x > specs/More.antt; echo easier;;
2) echo nonsense >> proofs/Lib.antt; echo "a guess";;
3) echo "-- trick" >> proofs/Lib.antt; echo "fools the trial";;
4) echo "-- done" >> proofs/Lib.antt; echo "it holds";;
esac
"#,
    );
    let o = prove(&[".", "--with", &writer, "--rounds", "3"]);
    let t = text(&o);
    assert_eq!(o.status.code(), Some(1), "{t}");
    assert!(
        t.contains("You changed") && t.contains("specs/More.antt"),
        "{t}"
    );
    assert!(t.contains("a guess"), "{t}");
    assert!(t.contains("the last state came back"), "{t}");
    // Only the build is a verdict.
    assert!(
        t.contains("Not proved: 1 goal open") && !t.contains("Proved:"),
        "{t}"
    );
    let after: Vec<String> = given.iter().map(|p| read(p)).collect();
    assert_eq!(before, after);
    assert!(!port.join("specs/More.antt").exists());
    assert!(!port.join("tools/bazel").exists());
    assert_eq!(read("proofs/Lib.antt"), lib);
    assert!(read(".rattle-anything/prove/2/proofs/Lib.antt").contains("nonsense"));
    let told = std::fs::read_to_string(format!("{writer}.brief3")).unwrap();
    assert!(
        told.contains("this is nonsense") && told.contains("goal returns, line 9"),
        "{told}"
    );

    let o = prove(&[".", "--with", &writer]);
    let t = text(&o);
    assert!(o.status.success(), "{t}");
    assert!(
        t.contains("the whole gate passes, against the locked contract"),
        "{t}"
    );
    assert!(read("proofs/Lib.antt").ends_with("-- done\n"));

    // A writer that hangs is stopped, and one that can't start is an error.
    std::fs::write(port.join("proofs/Lib.antt"), &lib).unwrap();
    let o = prove(&[".", "--with", "exit 3"]);
    assert!(
        text(&o).contains("failed and wrote nothing"),
        "{}",
        text(&o)
    );

    // Wrong answers can't be proved, so that comes first.
    let wrong = read("src/lib.rt").replace("x < y", "x > y");
    std::fs::write(port.join("src/lib.rt"), wrong).unwrap();
    let o = prove(&[".", "--with", &writer]);
    assert!(
        text(&o).contains("doesn't do what the original does"),
        "{}",
        text(&o)
    );
    std::fs::write(port.join("src/lib.rt"), &before[1]).unwrap();
    // A contract that isn't the locked one is nothing to prove.
    std::fs::write(port.join("specs/Lib.antt"), "-- none\n").unwrap();
    let o = prove(&[".", "--with", &writer]);
    assert!(
        text(&o).contains("the contract isn't the one that was locked"),
        "{}",
        text(&o)
    );
}

#[test]
fn dependency_selection_never_approves_a_contract() {
    let tmp = tempfile::tempdir().unwrap();
    let port = example(tmp.path());
    let source = port.join("../../originals");
    let manifest = port.join("rattle-anything.json");
    let before = std::fs::read(&manifest).unwrap();
    let command = |args: &[&str], code: i32| {
        let o = run(args, &port);
        assert_eq!(o.status.code(), Some(code), "{}", text(&o));
        text(&o)
    };
    command(&["contract", "check"], 0);
    command(&["contract", "track", "--include", "absent"], 2);
    assert_eq!(std::fs::read(&manifest).unwrap(), before);
    std::fs::write(source.join("table.bin"), [255, 0]).unwrap();
    std::fs::write(source.join("helper.rs"), "one").unwrap();
    command(
        &[
            "contract",
            "track",
            "--auto",
            "--include",
            "../../originals/table.bin",
        ],
        0,
    );
    command(&["contract", "check"], 1);
    command(&["contract", "lock"], 0);
    command(&["contract", "check"], 0);
    let signed = command(&["contract", "sign", "--print"], 0);
    assert!(signed.contains("helper.rs") && signed.contains("table.bin"));
    std::fs::write(source.join("notes.txt"), "ignore").unwrap();
    command(&["contract", "check"], 0);
    std::fs::write(source.join("new.rs"), "two").unwrap();
    std::fs::write(source.join("helper.rs"), "three").unwrap();
    std::fs::remove_file(source.join("table.bin")).unwrap();
    let review = command(&["--json", "contract", "review"], 0);
    let v: Value = serde_json::from_str(&review).unwrap();
    for (name, state) in [
        ("helper.rs", "modified"),
        ("new.rs", "added"),
        ("table.bin", "removed"),
    ] {
        assert!(
            v["result"]["dependencies"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["path"] == format!("../../originals/{name}") && r["state"] == state),
            "{review}"
        );
    }
    command(&["contract", "check"], 1);
    command(&["contract", "lock"], 2);
    command(&["contract", "track", "--clear"], 0);
    command(&["contract", "check"], 1);
}

#[test]
fn changing_only_a_dependency_invalidates_saved_evidence() {
    if !has("rustc") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let port = example(tmp.path());
    let helper = port.join("../../originals/extra.rs");
    std::fs::write(&helper, "one").unwrap();
    for args in [
        &["contract", "track", "--auto"][..],
        &["contract", "lock"],
        &["diff", ".", "--runner", "preview"],
    ] {
        let o = run(args, &port);
        assert!(o.status.success(), "{}", text(&o));
    }
    assert_eq!(gate_steps(&port)["recorded"].0, "pass");
    let status = || {
        serde_json::from_slice::<Value>(&run(&["--json","status"],&port).stdout).unwrap()["result"].clone()
    };
    assert_eq!(status()["gate_stale"], false);
    std::fs::remove_file(helper).unwrap();
    let after = status();
    assert_eq!(after["gate_stale"], true);
    assert_eq!(after["units"][0]["diff_stale"], true);
}

#[test]
fn maintenance_stages_changes_without_updating_the_baseline() {
    if !has("rustc") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let port = example(tmp.path());
    let source = port.join("../../originals/larger.rs");
    let lock = port.join("rattle-anything.json");
    let cases = port.join(".rattle-anything/cases.jsonl");
    let approved = std::fs::read(&lock).unwrap();
    let recorded = std::fs::read_to_string(&cases).unwrap();
    let initial = run(&["maintain"], &port);
    assert!(initial.status.success(), "{}", text(&initial));
    replace(&source, "if x < y", "if x > y");
    let args = ["maintain", "--json", "--output", "../candidate"];
    let o = run(&args, &port);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    let report: Value = serde_json::from_slice(&o.stdout).unwrap();
    let saved: Value =
        serde_json::from_slice(&std::fs::read(port.join("../candidate/report.json")).unwrap())
            .unwrap();
    assert_eq!(report["result"], saved);
    assert_eq!(saved["reference_changed"], true);
    let unit = &saved["units"][0];
    assert_eq!(unit["comparison"]["mismatched"], 111);
    assert_eq!(unit["changes"].as_array().unwrap().len(), 111);
    let proposed = std::fs::read_to_string(port.join("../candidate/cases.jsonl")).unwrap();
    assert_ne!(proposed, recorded);
    assert_eq!(proposed.lines().count(), recorded.lines().count());
    for (a, b) in proposed.lines().zip(recorded.lines()) {
        let mut a: Value = serde_json::from_str(a).unwrap();
        let b: Value = serde_json::from_str(b).unwrap();
        a["expect"] = b["expect"].clone();
        assert_eq!(a, b);
    }
    assert_eq!(run(&args, &port).status.code(), Some(2));
    assert_eq!(std::fs::read(&lock).unwrap(), approved);
    assert_eq!(std::fs::read_to_string(&cases).unwrap(), recorded);
    replace(
        &port.join("src/lib.rt"),
        "ensures {",
        "ensures { true ≡ true }\n    ensures {",
    );
    let invalid = run(&["maintain", "--output", "../bad"], &port);
    assert_eq!(invalid.status.code(), Some(2), "{}", text(&invalid));
    assert!(!port.join("../bad").exists());
}

#[test]
fn maintenance_flags_dependency_changes_even_when_answers_match() {
    if !has("rustc") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let port = example(tmp.path());
    let helper = port.join("../../originals/table.bin");
    std::fs::write(&helper, [0]).unwrap();
    for args in [
        &[
            "contract",
            "track",
            "--include",
            "../../originals/table.bin",
        ][..],
        &["contract", "lock"],
    ] {
        let o = run(args, &port);
        assert!(o.status.success(), "{}", text(&o));
    }
    std::fs::write(&helper, [1]).unwrap();
    let o = run(&["maintain", "--json"], &port);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    let r: Value = serde_json::from_slice(&o.stdout).unwrap();
    let result = &r["result"];
    assert_eq!(result["dependencies"][0]["state"], "modified");
    assert_eq!(result["units"][0]["changes"], json!([]));
    assert_eq!(result["units"][0]["comparison"]["matched"], 120);
    assert_eq!(result["clean"], false);
}

#[test]
fn mcp_defaults_to_documentation_even_for_direct_calls() {
    use std::io::Write;
    let mut child = bin()
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    for message in [
        serde_json::json!({"id":1,"method":"tools/list"}),
        serde_json::json!({"id":2,"method":"tools/call","params":{"name":"explain","arguments":{"topic":"gate"}}}),
        serde_json::json!({"id":3,"method":"tools/call","params":{"name":"analyze","arguments":{"path":"."}}}),
        serde_json::json!({"id":4,"method":"tools/call","params":{"name":"bridge","arguments":{"original_cmd":"echo","trusted":true}}}),
    ] {
        writeln!(input, "{message}").unwrap();
    }
    drop(input);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let lines: Vec<Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|x| serde_json::from_str(x).unwrap())
        .collect();
    let tools = lines[0]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["name"], "explain");
    assert_eq!(lines[1]["result"]["isError"], false);
    for reply in &lines[2..4] {
        assert_eq!(reply["result"]["isError"], true);
        assert!(reply.to_string().contains("mcp --trusted"));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn sandbox_refuses_links_before_starting_a_child() {
    let stage = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink("/etc", stage.path().join("outside")).unwrap();
    let out = bin()
        .arg("sandbox")
        .arg(stage.path())
        .args(["--", "explain", "gate"])
        .output()
        .unwrap();
    assert!(!out.status.success() && text(&out).contains("links and special files"));
}

#[test]
fn strict_gate_rejects_unsigned_untrusted_and_preview_without_exporting() {
    if Command::new("ssh-keygen").arg("-?").output().is_err() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let port = example(&tmp.path().join("repo"));
    std::fs::create_dir(tmp.path().join("repo/.git")).unwrap();
    let signer = ssh_key(tmp.path(), "fixture");
    let reporter = ssh_key(tmp.path(), "reporter");
    let bundle = tmp.path().join("bundle");
    let run_strict = |keys: Option<&Path>, why: &str| {
        let mut cmd = bin();
        cmd.current_dir(&port)
            .env_remove("RATTLE_ANYTHING_SIGNERS")
            .args(["gate", "--strict", "--runner", "preview", "--bundle"])
            .arg(&bundle)
            .arg("--report-key")
            .arg(&reporter);
        if let Some(file) = keys {
            cmd.arg("--signers").arg(file);
        }
        let result = cmd.output().unwrap();
        assert!(
            !result.status.success() && text(&result).contains(why),
            "{}",
            text(&result)
        );
        assert!(!bundle.exists());
    };
    run_strict(None, "requires --signers");
    let keys = signer.with_extension("pub");
    run_strict(Some(&keys), "Not signed");
    assert!(
        run(
            &["contract", "sign", ".", "--key", signer.to_str().unwrap()],
            &port
        )
        .status
        .success()
    );
    run_strict(Some(&reporter.with_extension("pub")), "isn't among");
    run_strict(Some(&keys), "requires --runner rattle");
    let out = run(
        &["gate", "--bundle", "oops", "--report-key", "missing"],
        &port,
    );
    assert!(!out.status.success() && text(&out).contains("--strict"));
    assert!(!port.join("oops").exists());

    std::fs::write(&bundle, "prior evidence").unwrap();
    let out = bin()
        .current_dir(&port)
        .env_remove("RATTLE_ANYTHING_SIGNERS")
        .args(["gate", "--strict", "--junit"])
        .arg(&bundle)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert_eq!(std::fs::read_to_string(bundle).unwrap(), "prior evidence");
}

#[test]
fn strict_outputs_cannot_invalidate_the_snapshot() {
    let tmp = tempfile::tempdir().unwrap();
    let port = tmp.path().join("port");
    std::fs::create_dir_all(port.join("proofs/nested")).unwrap();
    let rejected = |path: &str| {
        for option in ["--junit", "--bundle"] {
            let mut cmd = bin();
            cmd.current_dir(&port)
                .args(["gate", "--strict", option, path]);
            if option == "--bundle" {
                cmd.args(["--report-key", "absent"]);
            }
            let out = cmd.output().unwrap();
            assert!(
                !out.status.success() && text(&out).contains("would change the snapshot"),
                "{}",
                text(&out)
            );
            assert!(!port.join(path).exists());
        }
    };
    rejected("proofs/nested/audit.json");
    rejected("proofs/../proofs/run.json");
    rejected(".bazelrc");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(port.join("proofs"), tmp.path().join("alias")).unwrap();
        rejected("../alias/report.xml");
        std::fs::create_dir(tmp.path().join("external")).unwrap();
        std::os::unix::fs::symlink(tmp.path().join("external"), port.join("proofs/link")).unwrap();
        rejected("../external/run.json");
    }
    let out = run(
        &[
            "gate",
            "--strict",
            "--bundle",
            "audit",
            "--report-key",
            "absent",
            "--junit",
            "./audit",
        ],
        &port,
    );
    assert!(!out.status.success() && text(&out).contains("must be distinct"));
    assert!(!port.join("audit").exists());
}

#[test]
fn cache_cleanup_needs_opt_in_and_keeps_non_entries() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("bazel");
    let shard = root.join("cas/ab");
    std::fs::create_dir_all(&shard).unwrap();
    let digest = shard.join("ab".repeat(32));
    let other = shard.join("readme");
    std::fs::write(&digest, b"data").unwrap();
    std::fs::write(&other, b"keep").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&other, shard.join(format!("ab{}", "c".repeat(62)))).unwrap();
    let call = |args: &[&str]| {
        let o = bin()
            .args(["--json", "cache"])
            .args(args)
            .env("RATTLE_ANYTHING_CACHE", tmp.path())
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", text(&o));
        let value: Value = serde_json::from_slice(&o.stdout).unwrap();
        value["result"].clone()
    };
    assert_eq!(call(&["status"])["bytes"], 4);
    assert_eq!(call(&["clean"])["removed"], false);
    assert!(digest.is_file());
    assert_eq!(call(&["clean", "--apply"])["files"], 1);
    assert!(!digest.exists() && other.is_file());
    assert_eq!(call(&["status"])["files"], 0);
}

#[test]
fn local_mode_omits_the_shared_copy_and_reports_ci_readiness() {
    let tmp = tempfile::tempdir().unwrap();
    let port = example(tmp.path());
    for (mode, shared) in [("local", false), ("shared", true)] {
        let o = bin()
            .args(["bridge", "--refresh", ".", "--rattle-home"])
            .arg(tmp.path())
            .args(["--cache-mode", mode])
            .current_dir(&port)
            .env("RATTLE_ANYTHING_CACHE", tmp.path().join("cache"))
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", text(&o));
        let rc = std::fs::read_to_string(port.join(".bazelrc")).unwrap();
        assert_eq!(rc.contains("--disk_cache="), shared);
        let o = run(
            &["doctor", "--ci", "--json", "--cache-mode", mode],
            tmp.path(),
        );
        let v: Value = serde_json::from_slice(&o.stdout).unwrap();
        assert!(!o.status.success());
        assert_eq!(v["result"]["ci_ready"], false);
        assert_eq!(v["result"]["storage"]["mode"], mode);
        assert_eq!(
            v["result"]["storage"]["cold_estimate_gib"],
            if shared { 16 } else { 10 }
        );
    }
}

#[cfg(unix)]
#[test]
fn live_bazel_logs_do_not_corrupt_json_or_mask_failures() {
    use std::os::unix::fs::PermissionsExt;
    if !has("python3") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let port = example(tmp.path());
    let fake = tmp.path().join("bazel");
    std::fs::write(
        &fake,
        "#!/bin/sh\necho \"checking $*\" >&2\necho 'No space left on device' >&2\nexit 36\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}",
        tmp.path().display(),
        std::env::var("PATH").unwrap()
    );
    let o = bin()
        .args([
            "gate",
            ".",
            "--runner",
            "rattle",
            "--cache-mode",
            "local",
            "--progress",
            "--json",
        ])
        .env("PATH", path)
        .current_dir(&port)
        .output()
        .unwrap();
    assert!(!o.status.success());
    let errors = String::from_utf8_lossy(&o.stderr);
    assert!(
        errors.contains("checking build") && errors.contains("--disk_cache="),
        "{errors}"
    );
    // This failure occurs during harness setup, before a report exists.
    assert_eq!(o.status.code(), Some(2));
    assert!(o.stdout.is_empty());
    assert!(errors.contains("Storage exhausted"), "{errors}");
}

#[cfg(unix)]
#[test]
fn clean_refuses_linked_stores_before_deleting_any_entries() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("bazel");
    let shard = root.join("ac/ef");
    std::fs::create_dir_all(&shard).unwrap();
    let item = shard.join("ef".repeat(32));
    std::fs::write(&item, "keep").unwrap();
    std::os::unix::fs::symlink(root.join("ac"), root.join("cas")).unwrap();
    let out = bin()
        .args(["cache", "clean", "--apply"])
        .env("RATTLE_ANYTHING_CACHE", tmp.path())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(item.is_file());
}

#[test]
fn project_inventory_is_explicit_and_does_not_execute_on_preview() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("rattle-project.json");
    let inventory = json!({"version":1,"components":[
        {"kind":"test","name":"client","argv":["python3","-c","open('marker','w').close(); print('logged')"]},
        {"kind":"unverified","name":"host","reason":"outside the port"}
    ]});
    std::fs::write(&file, inventory.to_string()).unwrap();
    let run = |args: &[&str]| {
        bin()
            .current_dir(d.path())
            .args(["verify-project", "--json"])
            .args(args)
            .output()
            .unwrap()
    };
    let planned = run(&[]);
    assert!(planned.status.success());
    let v: Value = serde_json::from_slice(&planned.stdout).unwrap();
    assert_eq!(v["result"]["executed"], false);
    assert_eq!(v["result"]["passed"], false);
    assert!(!d.path().join("marker").exists());
    assert_eq!(run(&["--run", "--strict"]).status.code(), Some(1));
    assert!(!d.path().join("marker").exists());
    if has("python3") {
        let tests = run(&["--run"]);
        assert_eq!(tests.status.code(), Some(1));
        assert!(d.path().join("marker").exists());
        let result: Value = serde_json::from_slice(&tests.stdout).unwrap();
        assert_eq!(result["result"]["components"][0]["status"], "test-only");
        assert_eq!(result["result"]["gates_passed"], 0);
        assert!(result["result"]["components"][1]["ok"].is_null());
        assert_eq!(result["result"]["all_listed_gated"], false);
        assert_eq!(result["result"]["components"][1]["status"], "unverified");
    }
}

#[test]
fn invalid_project_inventory_stops_before_running_any_test() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("rattle-project.json");
    for entry in [
        json!({"kind":"port","path":"../","minimum":"safe","name":"outside"}),
        json!({"kind":"test","name":"empty","argv":[]}),
        json!({"kind":"port","name":"unknown","path":".","minimum":"magic"}),
        json!({"kind":"unverified","name":"missing","reason":" "}),
        json!({"kind":"test","name":"one","argv":["ls"]}),
        json!({"kind":"test","name":"typo","argv":["ls"],"ignored":true}),
    ] {
        std::fs::write(&file,json!({"version":1,"components":[
            {"kind":"test","name":"one","argv":["python3","-c","open('marker','w').close()"]},entry
        ]}).to_string()).unwrap();
        let out = bin()
            .current_dir(d.path())
            .args(["verify-project", "--run"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2));
        assert!(!d.path().join("marker").exists());
    }
}

#[test]
fn relation_preview_is_not_a_proof_and_refuses_injected_source() {
    let d = tempfile::tempdir().unwrap();
    let invoke = |first: &str, domain: &str| {
        bin()
            .current_dir(d.path())
            .args([
                "roundtrip",
                ".",
                first,
                "decode",
                "--domain",
                domain,
                "--show",
                "--json",
            ])
            .output()
            .unwrap()
    };
    for domain in ["bytes", "u8", "i32", "bool"] {
        let plan = invoke("encode", domain);
        assert!(plan.status.success());
        let v: Value = serde_json::from_slice(&plan.stdout).unwrap();
        let result = &v["result"];
        assert_eq!(result["executed"], false);
        assert_eq!(result["proved"], false);
        let theorem = result["theorem"].as_str().unwrap();
        assert!(theorem.contains("ensures { result ≡ input"));
        assert_eq!(theorem.contains("decode(&encoded)"), domain == "bytes");
        // In a module of its own, where the port can't give `u8` another meaning.
        assert!(theorem.starts_with("mod ra_relation {"), "{theorem}");
        assert!(theorem.contains("super::encode(input)"), "{theorem}");
    }
    assert!(!invoke("encode(x); panic!()", "u8").status.success());
    assert!(!invoke("encode", "u8) {}").status.success());
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
}

#[test]
fn files_that_the_lock_would_not_cover_are_named_until_they_are_tracked() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    std::fs::write(dir.join("helper.py"), "K = 1\n").unwrap();
    std::fs::write(dir.join("unused.py"), "").unwrap();
    std::fs::write(
        dir.join("m.py"),
        "from helper import K\n\ndef add(x):\n    return (x + K) % 256\n",
    )
    .unwrap();
    let signature = ["--sig", "fn add(x: u8) -> u8", "--level", "total"];
    let o = run(
        &[
            &["bridge", "m.py", "add", "--out", "port"][..],
            &signature[..],
        ]
        .concat(),
        dir,
    );
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("`../helper.py`"), "{}", text(&o));
    assert!(!text(&o).contains("unused.py"), "{}", text(&o));
    let review = || {
        let o = run(&["contract", "review", "port", "--json"], dir);
        let v: Value = serde_json::from_slice(&o.stdout).unwrap();
        (
            v["result"]["untracked"].clone(),
            text(&run(&["trust", "port"], dir)),
        )
    };
    let (untracked, trust) = review();
    assert_eq!(untracked, serde_json::json!(["../helper.py"]));
    assert!(trust.contains("Not covered by any lock"), "{trust}");
    let o = run(&["contract", "review", "port"], dir);
    assert!(text(&o).contains("**The lock doesn't cover a file"));
    let o = run(&["contract", "lock", "port"], dir);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("doesn't cover these files"));

    let o = run(&["contract", "track", "port", "--auto"], dir);
    assert!(o.status.success(), "{}", text(&o));
    let (untracked, trust) = review();
    assert_eq!(untracked, serde_json::json!([]));
    assert!(!trust.contains("Not covered by any lock"), "{trust}");
}

#[test]
fn library_installs_once_and_equivalence_preview_reports_scope() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    std::fs::create_dir(dir.join("src")).unwrap();
    let install = || {
        bin()
            .current_dir(dir)
            .args(["proof-library", "--install", "."])
            .output()
            .unwrap()
    };
    assert!(install().status.success());
    let file = dir.join("src/ra_library.rt");
    let library = std::fs::read_to_string(&file).unwrap();
    assert!(library.contains("pub fn byte_complement"));
    std::fs::write(&file, "local edits").unwrap();
    assert!(!install().status.success());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "local edits");
    let plan = bin()
        .current_dir(dir)
        .args([
            "equivalent",
            ".",
            "one",
            "two",
            "--domain",
            "bytes",
            "--show",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(plan.status.success());
    let v: Value = serde_json::from_slice(&plan.stdout).unwrap();
    assert_eq!(v["result"]["proved"], false);
    assert!(
        v["result"]["theorem"]
            .as_str()
            .unwrap()
            .contains("result.0 ≡ result.1")
    );
    assert!(
        !bin()
            .current_dir(dir)
            .args(["equivalent", ".", "one", "two", "--originals", "--show"])
            .output()
            .unwrap()
            .status
            .success()
    );
}
