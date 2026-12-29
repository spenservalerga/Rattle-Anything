# Security

Report issues affecting the latest stable version or main through [private vulnerability
reporting](https://github.com/spenservalerga/Rattle-Anything/security/advisories/new)
when available. If GitHub does not offer that option, open a public issue asking
@spenservalerga for a private channel. Keep details, reproductions and secrets out of
the issue. Privately include the version, OS, impact and a minimal redacted example.

## Trust boundaries

Recording and verification can run the original, the port, project commands and
compilers with your privileges. Treat the checkout, inputs, model writers, MCP clients
and build tools as executable code. Use a disposable isolated machine without
credentials for untrusted projects. Review the original, tracked dependencies,
generated code and contracts independently. Only a human may approve a lock.
A passing proof applies to the stated contract and assumptions.

## Distribution

install.sh always checks the archive's SHA-256. That comes from the same release page,
so it finds a broken download and not a replaced release. With a current GitHub CLI that
is signed in, the script also requires GitHub provenance from this repository's release
workflow, hosted runners and the selected tag, even for mirrored archives, and installs
nothing without it. It prints which checks it made. Where this matters, use a reviewed
copy of the script, set RATTLE_ANYTHING_REQUIRE_PROVENANCE=1, which refuses to go on
without the GitHub CLI, and pin a known version to prevent rollback. Archives from
before v0.12.1 have no provenance, so that check refuses them.
For older versions use cargo install rattle-anything-cli --locked --version '=0.11.0'
with the desired exact version. Inspect the target's .cdx.json for Cargo build and
runtime dependencies. It excludes OS packages and the separately installed compiler.

## Maintainers

- Review CI, Security, applicable Proofs and upstream checks before merging. After the
  checks are available, an administrator can run `bash security/configure.sh` with
  authenticated gh and jq. Inspect the rules in security/ first. They require a PR
  and green core checks, leave approval counts at zero for a sole maintainer, and
  prevent moving or deleting release tags. Restrict tag creation to release managers
  if adding collaborators. Confirm settings in GitHub after application, including
  private reporting, vulnerability alerts and immutable releases. The files alone
  do not activate server settings.
- To release, open Actions > Publish a version > Run workflow, on main, and type the
  version. It refuses if Cargo, plugin and changelog don't all have that version, or if a
  check of that commit hasn't passed. Then it creates the vX.Y.Z tag and starts Release on it.
  Pushing the tag by hand works too. Don't create the release on GitHub's releases page:
  releases are immutable, so the workflow couldn't add its files.
- Wait for Release. The workflow verifies the attested assets, assembles a draft,
  publishes it and then publishes the crate. Retry failed jobs with the original
  artifacts. Investigate mismatches and use a new version for corrections.
- Configure a crates.io trusted publisher for rattle-anything-cli with repository
  spenservalerga/Rattle-Anything and workflow release.yml. Then set the Actions
  variable CRATES_IO_TRUSTED_PUBLISHING=true. This selects OIDC and disables token
  fallback. After confirming publication, revoke the old registry token and delete
  its secret. Until migration use a short-lived token scoped to this crate.

## Isolated execution (v0.13.0 and later)

Linux hosts need unprivileged user namespaces, bubblewrap with --disable-userns,
GNU timeout and util-linux prlimit. The sandbox fails closed if unavailable.
Stage only the port and its inputs, including the original at its expected
relative path. Use a private directory without concurrent changes, symlinks,
special files, Git metadata, credentials or mounted filesystems. For example,

```sh
rattle-anything sandbox stage --tools "$(rustc --print sysroot)" -- diff port --runner preview
rattle-anything sandbox stage --seconds 120 -- mcp --trusted
```

The CLI works in a disposable copy at /work. Use relative paths there. An MCP
session can bridge, record and diff in the same copy. When it exits, keep only
the results you captured on stdout. The sandbox clears inherited variables,
uses fresh PID, user and network namespaces, and exposes system binaries and
libraries plus an optional standalone toolchain read-only. Pre-stage everything
an offline build needs. A missing compiler, Bazel dependency or proof cannot
be replaced by a preview. Standard CLI commands outside the sandbox still
inherit your environment and access.

For a local writer that reads a brief on stdin, use a command such as
`rattle-anything prove port --with 'rattle-anything sandbox . --writer -- python3 writer.py'`.
The writer sees the project read-only except for existing top-level proofs/*.antt
files. Write them in place. These edits persist, including on a failed run.
Review them before use. The parent verifier and shell are outside that writer
sandbox, so use a trusted outer command and trusted verifier environment.

Defaults are 600 seconds wall time and per-process CPU (--seconds), 4096 MiB
address space per process (--memory), 512 processes/threads per real user
(--processes), 128 MiB per file, 512 MiB scratch and a 1 GiB work copy.
These are resource limits, not an aggregate memory quota. Use a disposable
VM with a cgroup budget for adversarial inputs. Treat stdout as untrusted.
MCP defaults to embedded documentation only. The --trusted switch grants
the full tool set, including command execution. Grant it only for trusted
clients and inputs or in an isolated environment.

## Strict verification and signed audit history (v0.14.0 and later)

Use a trusted verification host with a reviewed checkout and build tools. Have a
human review, lock and sign the contract separately. Keep the approval key off
the verification host. Use a separate OpenSSH verifier key, preferably on a
hardware device requiring confirmation. Any unisolated code running as the
verifier can access ordinary key files and agents. Never expose a signing key
to an untrusted job. Keep both lists of public keys outside the repository.

```sh
# A signed, matching lock is required even at the safe level.
rattle-anything gate port --strict --runner rattle --signers "$HOME/approvers"

# Write a new evidence file after a passing gate. Existing files are refused.
rattle-anything gate port --strict --runner rattle --signers "$HOME/approvers" \
  --report-key "$HOME/.ssh/verifier" --bundle first.json

# Record the printed SHA-256 in an independent, access-controlled log.
# Set FIRST to that trusted digest before linking the next run.
rattle-anything gate port --strict --runner rattle --signers "$HOME/approvers" \
  --report-key "$HOME/.ssh/verifier" --previous "$FIRST" --bundle second.json

# Supply the latest digest from that independent log, and all files in order.
rattle-anything evidence port first.json second.json --head "$LATEST" \
  --signers "$HOME/approvers" --report-signers "$HOME/verifiers"
```

Use distinct fresh paths outside fingerprinted inputs for both the bundle and strict JUnit report. For example, keep both in a separate audit directory.
The two trust lists accept bare public keys or OpenSSH allowed-signers entries.
The contract namespace is rattle-anything and the report namespace is
rattle-anything-evidence. Keep previous public keys available for historical
checks. A verified history requires every signature and link, the independent
head, and a latest snapshot matching the current project and CLI. Without an
external head an attacker could truncate a valid history.

The signed payload is UTF-8 compact JSON with recursively sorted keys and a
final newline. It includes the contract statement and signature, CLI version,
distribution toolchain pin, requested held-out count, gate report with input
fingerprint, and previous file digest. Identical data has one encoding.
Signatures, host-specific paths and results can differ between runs. Treat
reports as sensitive. Archive the reviewed source, inputs and actual build
environment separately to reproduce a run. The distribution pin describes
the CLI's default, not the identity of a custom build toolchain. Verification
authenticates the recorded result. Only a new gate reruns the proofs.
