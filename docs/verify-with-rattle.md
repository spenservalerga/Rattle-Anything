# Verifying ports with Rattle's toolchain

Without Rattle, Rattle Anything checks behavior: the port matches the original on recorded and
held-out inputs (the `preview` runner). The gate passes only when Rattle itself has built the
port and checked every proof (the `rattle` runner). This guide sets that up and runs the
shipped examples through it.

## What it takes

| | |
| --- | --- |
| Machine | x86-64 Linux with AVX2 |
| Memory | 16 GiB to build ports, 32 GiB to bootstrap Rattle yourself. Less works with swap, slowly. |
| Time | minutes to install the toolchain, or 4–6 hours to bootstrap it on 12 cores; the first port's build then proves Rattle's standard library (17 minutes on the machine these notes come from), and later builds reuse it |
| Disk | about 1.1 GB for the installed toolchain, or 4.5 GB for Rattle's checkout after the bootstrap, 7 GB for the shared cache of the proved library, and about 7 GB of Bazel output per port |
| Network | GitHub, for Rattle and Bazel's releases, and `bcr.bazel.build`, Bazel's module registry |

`rattle-anything doctor` checks the machine, the tools and the toolchain, and says what is
missing.

## 1. Get Rattle

```sh
rattle-anything toolchain install
```

> The compiler isn't published yet, so the download fails for now. Until it is, build it as below,
> or pass `--from` a compiler that `toolchain/build.sh` made.

This needs Git, curl, tar and xz. It downloads Rattle's source from Anthropic's repository and a
compiler that this project built from that source, and puts them in
`~/.local/share/rattle-anything/toolchain` (or under `XDG_DATA_HOME`). The commit of the source and
the SHA-256 of the compiler are part of the `rattle-anything` program, and nothing is installed if
either differs. `rattle-anything toolchain status` checks them again later.

You then trust that the compiler was built from that source. `toolchain/build.sh` in this
repository is the script that builds it, the `Rattle toolchain` workflow runs it in public, and the
result is the same, byte for byte, on any machine. So you can check it, or not depend on it, by
building your own.

### Or bootstrap it yourself

```sh
git clone https://github.com/anthropics/rattle
cd rattle/rattle
./bootstrap.sh
```

The bootstrap builds AnTT with Cargo, a first compiler with AnTT, and then the compiler with
itself until two builds match byte for byte. The result is `rattle/build/rattle`. Rattle's
README says what each stage does and what is trusted; a healthy run can be silent for an hour.

The first stage, `rattle/build/stage1/bootstrap`, is done after about a third of that time.
It can't check proofs, but `--runner unproved` uses it to build and run ports with Rattle's own
compiler, so behavior in Rattle's dialect can be checked while the rest builds.

## 2. Install Bazel

Rattle's rules run under Bazel, at the version in `rattle/.bazelversion` (9.3.1 when these notes
were written). [Bazelisk](https://github.com/bazelbuild/bazelisk) installed as `bazel` fetches
that version for each port, because bridge copies `.bazelversion` into it. Where
`releases.bazel.build` can't be reached, setting
`BAZELISK_BASE_URL=https://github.com/bazelbuild/bazel/releases/download` fetches the same
releases from GitHub.

## 3. Point Rattle Anything at it

An installed toolchain is found by itself. For your own bootstrap, set `RATTLE_HOME`, which comes
before an installed one:

```sh
export RATTLE_HOME=/path/to/rattle     # the repository, with rattle/ and antt/ in it
rattle-anything doctor
```

```text
 ok   bazel            /usr/local/bin/bazel (bazel 9.3.1)
 ok   RATTLE_HOME      /path/to/rattle
 ok   rattle compiler  /path/to/rattle/rattle/build/rattle
 ...
Ready for Rattle builds: diff, mutate and gate can check proofs.
```

A port bridged when Rattle is there gets its paths in `MODULE.bazel` and `.bazelrc`. For a
port made elsewhere, or one of the shipped examples, write them with:

```sh
rattle-anything bridge --refresh examples/ports/utf8-rt
```

`.bazelrc` also names a Bazel disk cache shared by every port (`~/.cache/rattle-anything/bazel`),
so Rattle's standard library is proved once rather than once per port. Neither file belongs
in git: they name this machine's paths, and the generated `.gitignore` leaves them out.

## 4. Run the gate

```sh
rattle-anything gate examples/ports/utf8-rt --runner rattle
```

```text
pass  recorded  `valid_rune`: 200/200 match
                ...
pass  held-out  `append_rune`: 100/100 fresh and perturbed inputs match
pass  proofs    `bazel build //:port` checked every proof, with no axioms

Gate passed. Rattle checked that the port meets its locked contract, and it matched the original on every input tried.
```

The behavior steps build the harness with Rattle through Bazel and replay the recording. The
`proofs` step runs `bazel build //:port`, which checks every proof and lists any axioms the
build assumed; the gate refuses axioms the user didn't accept at the lock.

A port is a library. Rattle's threat model says that some checks only run on a whole program,
so rely on the port's contract from a program that Rattle verified.

A port with a `requires` gets one more step. A proof takes the `requires` as given, so the gate
writes a crate that calls the port with each recorded input the original answers, and has Rattle
prove that each call is allowed:

```text
FAIL  requires  `larger`: the original answers 120 recorded inputs, and Rattle can't show that `requires` allows 56 of them; the user accepted 0
                - larger(0, 0)
                ...
```

Then plant bugs and see each one refused:

```sh
rattle-anything mutate examples/ports/utf8-rt --runner rattle --proofs
```

## When proofs fail

The build prints each goal its tactic didn't prove, the facts known there, and a stub to
answer it with. `rattle-anything explain proofs` collects what proved the shipped examples:
loop invariants, rule sets that teach the default tactic list and bit laws, how to chain
lemmas through `omega`, and the goals that Rattle's checked `as` raises. Rattle's own skill,
`skills/rattle` in its repository, is the reference for the proof language.

After the first build, a rebuild after an edit to the port or its proofs takes seconds, so it
pays to iterate on one goal at a time.

## Housekeeping

- **Memory.** Rattle's prover runs one job per core and says when memory is short. Run one port's
  build at a time on a small machine.
- **Disk.** Each port's Bazel output holds a copy of the proved standard library. `bazel clean
  --expunge` in a finished port gives the space back; the shared cache keeps the next build
  fast.
- **Without Bazel.** `--runner unproved` needs only the compiler (`RATTLE_COMPILER`, or the one
  that step 1 set up). It compiles the standard library once per compiler into
  `~/.cache/rattle-anything` and runs the behavior steps in Rattle's semantics. It never
  passes the gate, since it checks no proofs.
