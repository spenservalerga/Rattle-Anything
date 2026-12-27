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

Use a reviewed copy of install.sh from v0.12.1 or newer with a current authenticated
GitHub CLI. It requires a checksum and GitHub provenance from this repository's
release workflow, hosted runners and the selected tag, even for mirrored archives.
Pin a known version to prevent rollback. Older unsigned archives will be refused.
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
- Create a vX.Y.Z tag on the tested main commit matching Cargo, plugin and changelog.
  Wait for Release. The workflow verifies the attested assets, assembles a draft,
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
