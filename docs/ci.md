# In CI

[All docs](README.md)

An agent could change this tool or its settings on its own machine, so a gate that counts runs somewhere else. For who may
lock a contract, see [a lock that only you can make](contracts.md#a-lock-that-only-you-can-make). For signed evidence of
each run, see [strict verification](../SECURITY.md#strict-verification-and-signed-audit-history-v0140-and-later).

## Reports

```sh
rattle-anything --json gate port --runner rattle --junit gate.xml > gate.json
```

Publish `gate.xml` as a JUnit test report even if the command fails. Each gate step
is a test case. Failures carry the diagnostics, and notes appear in `system-out`.
The suite properties identify the first unit, level, runner and input fingerprint.
A setup error such as a missing manifest produces one error case. Use a writable
output directory outside the port. The report replaces any file at the given path.

The exit code is 0 for a passed gate, 1 for a failed gate and 2 for a command error.
A preview run always fails the proof check. For completed runs, `gate.json` also
includes per-unit comparison counts in `result.comparisons`. A command error goes
to stderr and can leave redirected JSON empty.

## Several ports in one checkout

List them in `rattle-project.json` at the root of the repository, with everything else that you want accounted for:

```json
{
  "version": 1,
  "components": [
    {"kind":"port", "name":"larger", "path":"examples/ports/larger-rt", "minimum":"correct"},
    {"kind":"test", "name":"host", "argv":["cargo","test","--locked"]},
    {"kind":"unverified", "name":"deployment", "reason":"managed by the operator"}
  ]
}
```

| Kind | What it is |
| --- | --- |
| `port` | A port inside this root, for Rattle's own runner. `minimum` is the lowest level it may have, so that nobody lowers it by accident. |
| `test` | A command, with its arguments as they are, which runs in the folder of the inventory. |
| `unverified` | A gap that you know of, and why. |

```sh
rattle-anything verify-project                 # checks the plan and runs nothing
rattle-anything verify-project --run --json    # runs each gate and test
```

`--run` runs the originals, the builds and the tests with your rights, so read the inventory first and use a checkout that
you trust. The output of the tests goes to stderr. Nothing bounds their time, so use the CI job's timeout.

- A run needs at least one gate that passes with Rattle, and fails if any port or test does.
- The results have each port's level, lock, comparison counts and proof steps. Tests and gaps are listed apart from the
  ports.
- The summary is about the inventory only, and a plan can be valid without any proof having run.
- For a release, `--run --strict --signers KEYS` requires a matching signed contract for every component, and refuses
  tests and gaps. It checks the signatures, and the fingerprints again after the run. For signed evidence, run a strict
  gate for each port.

## Storage and build progress

A runner with one project can keep Bazel's workspace cache alone, without a second copy of the proved standard library:

```sh
rattle-anything doctor --ci --cache-mode local
rattle-anything bridge --refresh my-port --cache-mode local
rattle-anything gate my-port --runner rattle --cache-mode local --progress --json > gate.json
```

**Space.** Have about 10 GiB free for one local workspace, or 16 GiB with a shared cache, some 7 GiB of which is for cached
objects. These are careful estimates for the pinned toolchain, and a warm build can need much less.

**`doctor --ci`** fails if the toolchain for proofs is missing, or if there is too little space for a first build or no
telling how much there is. It looks at Bazel's usual output folder and the shared cache, so check any other output folder
yourself. Without `--ci`, `doctor` still accepts a machine that can only do previews.

**`--cache-mode`** is `shared` unless you say otherwise to `bridge`. A gate does what the workspace was generated with,
and the option overrides that for one run.

**`--progress`** sends Bazel's messages and the seconds so far to stderr. Use it only where build paths and details may be
in the log.

**Cleaning up.** `cache status` says how many entries the shared cache has, and their size. `cache clean` lists what it
would delete, and `cache clean --apply` deletes it. Stop all builds first, and make sure that the path is your own private
cache. It removes generated action and content records only: outputs of workspaces, compilers and the library cache of
`unproved` stay. Bazel's own `clean`, in a workspace, frees that workspace's outputs.
