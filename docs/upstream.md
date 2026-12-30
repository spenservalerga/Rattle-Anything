# Following Rattle upstream

[All docs](README.md)

**Stable** is the source revision and compiler SHA-256 in [rattle.lock](../toolchain/rattle.lock).
Each CLI embeds that pair and checks it on installation. An installed CLI stays on
that version. The weekly [Proofs](../.github/workflows/proofs.yml) run checks the
stable version. Run `rattle-anything toolchain status` to check your copy.
Unset `RATTLE_HOME` to use the installed compiler.

**Experimental** runs on disposable GitHub-hosted Linux machines in
[Upstream compatibility](../.github/workflows/upstream.yml). Its artifacts expire.
Nothing in this workflow publishes a compiler, merges a pull request, updates an
installed CLI, locks a contract or calls a model.

## Detection and cost

Once the workflow is on the default branch, it checks Anthropic's main commit
and most recently published non-prerelease among the last 100 releases at
05:41 UTC daily. It resolves tags to commits and accepts only descendants
of the stable pin. Divergence requires inspection. The job summary shows both
observed revisions and the reasons for skips.

The scheduled run selects at most one revision. It prefers a new release,
then the current main tip. An identical tip and tag cost one build pair.
Attempt artifacts suppress repeats, even after failure, for up to 90 days
or until deleted. Expired attempts can be tested again. Each new compiler
takes two independent multistage builds, potentially many runner hours and
several GB of artifact storage. Check your Actions quota. To pause the daily
runs, disable only Upstream compatibility in Actions.

From Actions, **Run workflow** on main with one of these targets.

| Target | Effect |
| --- | --- |
| auto | Use the daily selection rules. |
| main or release | Retry that upstream revision even after a failed attempt. Stable and older revisions still skip. |
| smoke | Exercise installation and the compatibility suite using the published stable archive. Skip bootstrapping and proposals. |

Pull requests changing the coordinator run the smoke path. For a quick offline
check run `python3 toolchain/test_upstream.py` with Python 3.11 or later.

## What a candidate must pass

1. Two independent runs of the Rattle bootstrap must each reach identical stages
   4 and 5. A fresh runner reads the compiler from both archives and compares the
   executable hashes without running them. The stable smoke check uses the
   embedded digest instead. Matching hashes establish reproducibility, not that
   the upstream code is safe.
2. A disposable checkout stages the candidate lock before compiling the CLI.
   Formatting, Clippy, Rust tests and selftest must pass.
3. Each of four jobs installs the verified compiler and exact upstream source
   with the candidate CLI. The jobs start without stable Bazel caches. They
   cover every example port, planted proof failures, writing and stress checks.
4. The Go path benchmark must meet its coverage and comparison thresholds and
   pass real proofs while refusing the missing human approval. All proof tasks
   run with `--check`, which checks their setup and open goals without a writer.

See the run summary, `compatibility-report` JSON and `experimental-measurements`.
A failed build or check blocks the draft. The report links to failed jobs, lists failing steps when the
Actions API is available, and suggests where to look first. For a changed language rule or API, adapt the port or generator in a
reviewed change and retry. Preserve the negative tests and proof gate.

## Review and promotion

Only the proposal job can write. It runs in a fresh checkout of the original
workflow commit without loading any candidate artifact. It refuses a moved
main branch and opens a draft changing just the two pin values. The repository
must allow GitHub Actions to create pull requests. If that setting is disabled,
use the verified run's revision and compiler hash to create the same draft by
hand. A branch left behind by an interrupted proposal can be used after checking
its diff. The job never force pushes.

1. Review the upstream source diff, build logs, hashes and all test results.
   Obtain the `experimental-compiler` artifact from that run before it expires
   (30 days). Inspect the archive contents and notices. Use a disposable Linux
   machine to test the draft CLI with the archive.

   ```sh
   cargo build --release --locked
   export XDG_DATA_HOME="$(mktemp -d)"
   unset RATTLE_HOME
   target/release/rattle-anything toolchain install --from "$ARCHIVE"
   target/release/rattle-anything toolchain status
   ```

2. After review, publish the verified archive as a separate GitHub **prerelease**
   named `toolchain-<first 12 characters of the Rattle commit>`, with asset
   `rattle-<same 12 characters>-x86_64-linux.tar.xz`. Keep earlier releases
   available. Never overwrite an existing version. The archive cannot replace
   a normal CLI release.
3. A maintainer marks the draft ready for review. This human event runs CI and
   Proofs even if GitHub suppressed checks on the bot's original PR creation.
   Require both to pass on the reviewed diff, including installation from the
   published URL, before merging. Update any necessary integration code in
   reviewed commits. Ship a new CLI release to make the pin available to users.
4. For existing ports, refresh generated files with `bridge --refresh DIR`,
   inspect changes, and run the full gate again. Only the user approves any
   changes to the contract.

## Rollback

Close an unsuitable draft. For a merged regression, revert the pin and any
coupled integration changes together through a PR. Run CI and Proofs with the
previous archive before shipping a corrective CLI. Users can reinstall their
last working CLI with `RATTLE_ANYTHING_VERSION` and the installer, run
`toolchain install`, refresh their ports and rerun the gate. Keep installations
and checked-out projects separate when comparing versions.
