# Install

[All docs](README.md)

## With Cargo

You need Rust 1.88 or newer.

```sh
cargo install rattle-anything-cli
rattle-anything doctor
rattle-anything selftest
```

The crate is `rattle-anything-cli`; the command it installs is `rattle-anything`. (The crate
named `rattle-anything` on crates.io is another project.) To install from this repository's
main branch, use `cargo install --git https://github.com/spenservalerga/Rattle-Anything`.

## Without Rust

On x86-64 Linux or macOS, the install script fetches a prebuilt binary from the
latest release, checks its SHA-256, and puts it in `~/.local/bin`:

```sh
curl -fsSL https://raw.githubusercontent.com/spenservalerga/Rattle-Anything/main/install.sh | sh
```

If the [GitHub CLI](https://cli.github.com) is installed and signed in, the script also checks that
this repository's release workflow built the download, and installs nothing if that fails. It
says which checks it made. `RATTLE_ANYTHING_REQUIRE_PROVENANCE=1` makes the second one a must.

`RATTLE_ANYTHING_VERSION=v0.19.1` picks a release and `RATTLE_ANYTHING_INSTALL_DIR` the folder.
See [security and provenance](../SECURITY.md) for what each check is worth.

## What else to have

| For | You need |
| --- | --- |
| Previews, which compile the port without Rattle | Rust |
| Originals in Python, and the selftest | Python 3 |
| Originals in TypeScript or JavaScript | Node.js 22.7+ |
| Originals in Rust, C or Go | Rust, `cc` or `go` |
| Checking proofs | x86-64 Linux, [Bazelisk](https://github.com/bazelbuild/bazelisk) installed as `bazel`, and `rattle-anything toolchain install`, which gets Rattle's source and compiler. [Verify with Rattle](verify-with-rattle.md) goes through it. |

Rattle makes programs only for x86-64 Linux: not for phones, macOS or native Windows.
Recording and previews work on macOS too.

The CLI pins a verified compiler. [Following Rattle upstream](upstream.md) explains daily candidate checks, review and
rollback.

## See whether it works

`rattle-anything doctor` says what this machine can do, and the command that fixes each missing piece.

`selftest` builds a throwaway project from a one-line Python function, `"@" in text`, and
plants wrong Rattle ports to check that each check refuses its port:

```text
ok    record               expected values from Python: 80 returned a value, 0 failed ...
ok    wrong port           expected diff fails: 67/80 recorded cases match
ok    memorized table      expected recorded passes, held-out fails: recorded passed; held-out 40/60 match
ok    good port            expected recorded and held-out pass: held-out 60/60 match
ok    skipped proofs       expected lint refuses: RA012
ok    weakened contract    expected the lock notices: changed since the lock
```

The "memorized table" port copies every recorded answer into a `match`. It passes the
recording, then fails on inputs it hasn't seen, which come from another seed and from nudging
the recorded ones.
