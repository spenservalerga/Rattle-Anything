<h1 align="center">Rattle Anything</h1>

<p align="center"><b>Port code to Rattle, and prove it.</b></p>

<p align="center">
  <img src="examples/media/ship.gif" width="720" alt="A thousand ships whose pilots steer at the rock of a cave. Without a guard all of them crash. With a proved guard none does.">
</p>

<p align="center">1,000 pilots who want to crash. Without the guard they all do, within seconds. With it nobody can,<br>
in any cave, however they steer: that is proved. <a href="examples/README.md#a-ship-that-nobody-can-crash">How it works.</a></p>

Rattle Anything moves functions and whole programs from Python, TypeScript/JavaScript, Rust,
Go and C into
[Rattle](https://github.com/anthropics/rattle), Anthropic's Rust-like language whose programs
come with machine-checked proofs. It records what the original does, replays the same inputs
against the Rattle port, and only calls the port done when its behavior matches **and**
Rattle's own build checks every proof **and** the contract those proofs prove is the one you
reviewed.

Some of [the examples](examples/README.md), each proved for every input and not only the ones tried:

- [A ship that nobody can crash](examples/README.md#a-ship-that-nobody-can-crash), above, and
  [a swarm of them in a tunnel](examples/README.md#the-same-in-3d).
- [Code that rewrites itself](examples/README.md#code-that-rewrites-itself): an AI made a function 2 million times as fast,
  and nobody has to read the new code.
- [A QR code maker](examples/README.md#a-qr-code-maker), and a reader that still gets the text back when part of the code
  is torn out.
- [A museum of famous bugs](examples/README.md#a-museum-of-famous-bugs), such as Heartbleed, each refused by the proof.
- [Go's whole `unicode/utf8` library](examples/README.md#utf-8-from-gos-standard-library), and
  [an image format](examples/README.md#an-image-format) whose reader no file can crash.
- [The Game of Life at full speed](examples/README.md#life-at-full-speed), and
  [a compressor](examples/README.md#a-compressor-that-knows-the-rules) that gives back every recording exactly.

<p align="center">
  <img src="examples/media/gate.gif" width="792" alt="A port with a bug passes every test, and the gate refuses it because its proof fails. Without the bug, the gate passes.">
</p>

<p align="center">A bug that every test misses, <a href="examples/README.md#a-bug-that-no-test-finds">refused by the proof</a>.</p>

It follows the shape of [rust-anything](https://github.com/erkamyaman/rust-anything) (record,
port, diff, gate) and of [REA](https://github.com/morluto/rea) and
[Craft Anything](https://github.com/storytold/craft-anything) (one engine, driven from a CLI,
an MCP server or an agent skill), rebuilt around the thing that makes Rattle different: a port
can be proved, and the easiest way for an agent to get a proof to pass is to prove less.

> [!NOTE]
> Anthropic made Rattle. This tool is a hobby project, built with Claude to explore what Rattle can do. It isn't
> made or endorsed by Anthropic.

> [!WARNING]
> Rattle is a research preview, not security audited, and its authors say not to use it to
> verify untrusted code. Rattle Anything inherits every limit of Rattle's
> [threat model](https://github.com/anthropics/rattle/blob/main/rattle/docs/THREAT_MODEL.md).
> It is also new: see [Status](#status) for what has and hasn't been run.

> [!NOTE]
> Rattle makes programs only for x86-64 Linux: not for phones, macOS or native Windows.
> Recording and previews work on macOS too.

## Try it

Use Rust 1.88 or newer to build the CLI. Previews and Rust originals also need Rust.
The selftest uses Python. Node.js 22.7+ handles TypeScript originals, `cc` C originals
and `go` Go originals.

```sh
cargo install rattle-anything-cli
rattle-anything doctor
rattle-anything selftest
```

The crate is `rattle-anything-cli`; the command it installs is `rattle-anything`. (The crate
named `rattle-anything` on crates.io is another project.) To install from this repository's
main branch, use `cargo install --git https://github.com/spenservalerga/Rattle-Anything`.

Without Rust, on x86-64 Linux or macOS, the install script fetches a prebuilt binary from the
latest release, checks its SHA-256, and puts it in `~/.local/bin`:

```sh
curl -fsSL https://raw.githubusercontent.com/spenservalerga/Rattle-Anything/main/install.sh | sh
```

If the [GitHub CLI](https://cli.github.com) is installed and signed in, the script also checks that
this repository's release workflow built the download, and installs nothing if that fails. It
says which checks it made. `RATTLE_ANYTHING_REQUIRE_PROVENANCE=1` makes the second one a must.

`RATTLE_ANYTHING_VERSION=v0.19.0` picks a release and `RATTLE_ANYTHING_INSTALL_DIR` the folder.
Rust is still needed for previews.
See [security and provenance](SECURITY.md) for what each check is worth.

To check proofs as well, on x86-64 Linux, install
[Bazelisk](https://github.com/bazelbuild/bazelisk) as `bazel` and run
`rattle-anything toolchain install`, which gets Rattle's source and compiler: see
[Verify with Rattle](docs/verify-with-rattle.md).
The CLI pins a verified compiler. [Following Rattle upstream](docs/upstream.md)
explains daily candidate checks, review and rollback.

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

`gate --held-out N` tries up to N distinct inputs per unit. It removes duplicates across
both generators and the recording. If room remains, it walks small finite domains (up to
65,536 combinations). For example, after recording 200 distinct byte values, the default
budget of 100 covers the 56 remaining values exactly once.

## The verification ladder

A port picks a rung and can climb later. The gate checks that the source really reaches the
rung it claims.

| Level | Port | Rattle proves | You write |
| --- | --- | --- | --- |
| **L0 safe** | `src/lib.rs`, Rattle's Rust dialect | no undefined behavior | ordinary Rust. For a Rust original, `bridge` copies the function and this is often free. |
| **L1 panic-free** | `src/lib.rt`, `#[never_panics]` | no overflow, no bad index, no panic | proofs for each `+`, `[i]` and `as` |
| **L2 total** | `#[total]` | it also always returns | loop invariants and measures |
| **L3 correct** | `#[total]` + `ensures { result ≡ specs.f x y }` | the result meets a spec, for **every** input | a spec in AnTT, invariants, lemmas |

At L3 the recorded cases stop being the definition of correct and become a cross-check: the
proof covers every input, and the cases check that the spec says what the original does.

## The loop

```sh
rattle-anything analyze .                              # rank functions, suggest a level for each
rattle-anything bridge clamp.py clamp --level total    # scaffold rattle/clamp-rt
rattle-anything record rattle/clamp-rt                 # ground truth from the original
rattle-anything bugs rattle/clamp-rt                   # where the original itself goes wrong
#   ...write the port in rattle/clamp-rt/src/lib.rt...
rattle-anything diff rattle/clamp-rt --runner preview  # seconds: behavior only
rattle-anything lint rattle/clamp-rt                   # Rattle traps
rattle-anything goals rattle/clamp-rt                  # what Rattle can't prove yet
rattle-anything contract review rattle/clamp-rt        # the contract in plain words, with examples
rattle-anything contract lock rattle/clamp-rt          # you agree to it; the gate holds it fixed
rattle-anything mutate rattle/clamp-rt --proofs        # planted bugs must fail the cases or the proof
rattle-anything gate rattle/clamp-rt                   # done only when this passes
rattle-anything stress rattle/clamp-rt                 # what no proof covers: the stack, and the compiler
```

`bridge` writes a whole Bazel module for the port: `src/lib.rt` with a contract skeleton,
`specs/Lib.antt`, `proofs/Lib.antt` with the default tactic, `proofs/Invariants.antt`, a
generated harness in Rattle's Rust dialect, BUILD files, and a `TASK.md` for the agent doing
the port.

### What the gate checks

This is the shipped example, [`examples/ports/larger-rt`](examples/ports/larger-rt), at L3,
on a machine without Rattle's toolchain:

```text
Gate for `larger` at L3 correct: always returns, and its result meets the spec

pass  level     claims L3 correct, the source reaches L3 correct (#[total] with an ensures clause)
pass  lint      no Rattle traps that the gate refuses
pass  contract  unchanged since it was locked. Not signed, so this can't tell who locked it
pass  recorded  120/120 match
pass  domain    every recorded input is in the port's domain
pass  held-out  100/100 fresh and perturbed inputs match
FAIL  proofs    not checked: the runner is preview (rustc, contracts stripped). Only Rattle's own build (`--runner rattle`) checks proofs

Not passed: every behavior check passes, but no proof was checked. Run the gate with Rattle's toolchain (`--runner rattle`).
```

The gate never passes on a preview. With Rattle's toolchain, the `proofs` step runs
`bazel build //:port`, which checks every proof and prints any axioms the build assumed.

At L0 a passing gate establishes memory safety and reports the behavior comparisons separately.
Signing policy can require a lock even at L0. JSON and JUnit report the lock state under
`lock_status` (`missing`, `matches`, `changed` or `broken`). A matching lock does not establish
the signer's identity. Check the contract step for the signature result.

### A proved example that you can watch

[![Conway's Game of Life, drawn by a Rattle program](examples/media/life.gif)](examples/README.md)

Conway's Game of Life, ported from [Python](examples/originals/life.py) with every function
[proved](examples/ports/life-rt/src/lib.rt), and [a Rattle program](examples/life/main.rs) that animates
it. The drawing isn't proved. `rattle-anything run --release examples/life/main.rs` plays it in the
terminal, and [the examples page](examples/README.md) shows what one small bug does to it.

[![A race between two proved versions](examples/media/race.gif)](examples/README.md#life-at-full-speed)

On the right, [a second port](examples/ports/life-fast-rt/src/lib.rt) does 256 cells at a time, and Rattle
proved that it gives the same boards. The clip is in real time.

[![A recording of a board that somebody draws on, and the little of it that has to be stored](examples/media/packed.gif)](examples/README.md#a-compressor-that-knows-the-rules)

[A third](examples/ports/life-video-rt/src/lib.rt) packs recordings by storing only what the rules don't
predict: 13.1 MB to 23 KB here, where `xz -9` gets 932 KB. It is no use for other files, but Rattle proved
that every recording comes back exactly, whatever is in it.

[![A landscape rises from the sea and a castle is built on it, while its file grows from 13 bytes to 5,297](examples/media/world.gif)](examples/README.md#a-world-in-13-bytes)

[This one](examples/ports/world-rt/src/lib.rt) keeps a world of four million blocks as the seed it grew from
and what somebody built: 13 bytes for the land, 5,297 with the castle. Rattle proved that every world comes
back block for block, and that an untouched one never takes more than 78 bytes, however large it is.

[![Two QR codes that look alike: the proved port made one that opens this project, and with two digits swapped the other can't be read](examples/media/qr.png)](examples/README.md#a-qr-code-maker)

[A QR code maker](examples/ports/qr-rt/src/lib.rt). Rattle proved that whoever reads the code gets the text back,
for every text. `rattle-anything run --release examples/qr/main.rs "any text"` draws one in the terminal.

[![A QR code, and the same one with a hole that takes 382 of its 1,681 dots. Both open this project](examples/media/torn.png)](examples/README.md#a-torn-code-still-reads)

Its reader is proved as well: tear a code, or cover it in dirt, and the text still comes back as long as half as many
bytes are wrong as there are check bytes, wherever the damage is. It never makes up a text either.

[![An island that the proved port packed and gave back byte for byte, and the noise that comes back when one line says 63 in place of 62](examples/media/qoi.png)](examples/README.md#an-image-format)

[An image format](examples/ports/qoi-rt/src/lib.rt), QOI, ported from [its reference code in C](examples/originals/qoi.h).
Rattle proved that every picture comes back exactly, and that no file can crash the reader, however damaged it is.

[![Four famous bugs are planted in proved code, and each time Rattle says what no longer holds](examples/media/museum.gif)](examples/README.md#a-museum-of-famous-bugs)

[Four famous bugs](examples/README.md#a-museum-of-famous-bugs), Heartbleed among them, put back into code that
is proved. Each time, Rattle says what no longer holds.

[![A report on a C function that averages scores: an empty list divides by zero, and large scores wrap around](examples/media/bugs.png)](examples/README.md#what-is-wrong-with-the-original)

[What is wrong with the original?](examples/README.md#what-is-wrong-with-the-original) A faithful port copies its
bugs too, so `bugs` finds them first, and you decide what the port does.

[![A function that Rattle proved right runs out of stack with about 260,000 items, and dies](examples/media/stress.png)](examples/README.md#proved-and-it-still-dies)

[Proved, and it still dies.](examples/README.md#proved-and-it-still-dies) Rattle proves nothing about the stack, so
`stress` measures it. It also runs the port through both Rattle's compiler and Rust's, to catch the mistakes of either.

### A proved library from Go's standard library

[`examples/ports/utf8-rt`](examples/ports/utf8-rt) is the whole of Go's `unicode/utf8`, which much of Go's own library
builds on: all 15 functions, in one crate. With Rattle's toolchain its gate passes, proofs included. They share one spec,
which says what UTF-8 is and not how Go computes it. Here is all that it says of a rune of two bytes:

```text
later b = leb 128 b && ltb b 192
two p = (byte p 0 - 192) * 64 + (byte p 1 - 128)
is_two p = leb 192 (byte p 0) && ltb (byte p 0) 224 && later (byte p 1) && leb 128 (two p)
```

Go decodes with a table of 256 entries, a second table of what may come next, shifts and masks. Rattle checked that this
comes to the spec for every slice of bytes. So do the mask with which `Valid` tests eight bytes at once, and
the walk back from the end in `DecodeLastRune`.

The spec could be wrong too, and then the proofs would be of the wrong thing. So
[`proofs/Meaning.antt`](examples/ports/utf8-rt/proofs/Meaning.antt) has Rattle check what the spec comes to:

- Decoding gives back every rune that was encoded, whatever bytes follow it, and `DecodeLastRune` does whatever comes before.
- Encoding gives back the bytes that were decoded.
- `Valid` is true for the texts that Rattle's own library calls UTF-8, and for no others.
- `FullRune` is false just where some more bytes would make a longer rune.

To try it, run `rattle-anything toolchain install`, then
`rattle-anything bridge --refresh examples/ports/utf8-rt` (it writes this machine's paths
into `MODULE.bazel` and `.bazelrc`), then `rattle-anything gate examples/ports/utf8-rt --runner
rattle`. The original, [`examples/originals/utf8.go`](examples/originals/utf8.go), is Go 1.24.7's,
under [Go's BSD license](examples/originals/LICENSE-go), and so is the port derived from it.

Three things differ from Go. A Go string can hold any bytes, so the functions on strings take `&[u8]` here and call their
twins. `EncodeRune` panics in Go if the buffer is too short, and here a caller has to prove that it isn't.
And where Go saves a branch with a mask of all ones or none, the port has an `if`.

The [Go path benchmark](bench/path) exercises a second standard library package.
It compares all eight exported functions with Go 1.22.12, measures upstream statement
coverage and checks an L2 port with Rattle. Its generated contract awaits human review.

## Why a lock, lint and mutants

A proof is only as good as the claim it proves. Rattle's own skill for agents warns: "Never get
a pass by weakening a contract, strengthening a `requires`, or adding `proved = False`,
`unproved` or `axioms`", and "A contract can be too weak and still prove." Rattle Anything
turns those warnings into checks:

- **Contract lock.** `contract lock` hashes the function's marks, header and clauses, the
  crate's inner attributes, the constants and types that those name, and the files of `specs/`
  and `lemmas/`. It also covers the original: its file, function and command. Afterwards the
  gate refuses any change, an edit to the lock itself included, and shows the diff. Every
  level that proves something (L1 and up) needs a lock. Locking is your decision: the MCP
  server has no tool for it. The lock alone doesn't say who made it: anyone who can write
  `rattle-anything.json` can run `contract lock`, so review changes to it like code, or
  [sign it](#a-lock-that-only-you-can-make). To cover other files in the original's package, [select dependencies](#local-dependencies) before locking.
- **Recording.** The gate asks the original for every recorded answer again, so an edited or
  outdated recording fails.
- **Generated build files.** The gate takes only the build files and harness that the tool
  itself writes, so no spelling of `proved = False` skips a proof. `bridge --refresh` writes
  them again. A port may add axioms that you allowed in the lock, and `large`, `threads`,
  `proof_megabytes` or `fuel`, which give the prover more room.
- **Lint.** 20 rules (`rattle-anything explain rules`). The gate refuses errors such as a
  build file that isn't the generated one, an `extern` block whose
  contract becomes an axiom, an AnTT `axiom`, `requires { ⊥ }`, `panics_only_if { ⊤ }`, and a
  clause pattern like `Some LIMIT ↦` that binds a new variable instead of comparing with the
  constant. Other rules flag Rust habits that fail in Rattle: `xs.len()` in a clause, a `&`
  parameter without `.now`, linear structs, `Box<dyn S>` without `+ Drop`, iterator chains in
  total code.
- **Domain.** Where the original raises, or returns a value that doesn't fit the Rattle type
  (a Python int past `i64`), a port at L1 and up can't panic. It leaves those inputs out with a
  `requires`, or returns `Option`/`Result`. The gate counts them, with any where the original
  timed out, and you accept the count in the lock.
- **Requires.** A `requires` that leaves out inputs the original answers proves less than it
  seems. For each recorded input that the original answers, the gate has Rattle prove that the
  port may be called with it, and fails unless you accepted the ones that don't prove
  (`contract lock --accept-refused N`).
- **The original's own bugs.** A port that matches its original has its bugs too, and a recording can't tell. `bugs`
  runs the original on edge cases, random inputs and the recorded ones, twice, and lists where it crashes, hangs,
  refuses, changes an argument, or doesn't give the same answer again. In C it also sees numbers that wrap around,
  reads and writes outside an array and other undefined behavior, through the compiler's sanitizers, and in Go
  numbers that wrap around, in a rewritten copy. Each comes with its line and the smallest input found. You decide
  whether to fix the original, keep what it does or leave the input out. `contract review` shows what it found on
  the recorded inputs.
- **What the inputs reach.** `record` and `bugs` watch which lines of the original run, keep the inputs that reach new
  ones, and grow more from those, with words and numbers from the source. That finds a bug behind a check that no random
  input passes. Both say which lines were never reached, so you know what the recording is silent about. With
  `bugs --against FILE` each input also goes through a second implementation, in any of the five languages, and any
  difference is listed. A line that ran isn't a line that is right, so finding nothing still proves nothing.
- **Contract review.** `contract review` is a page to read before you lock, on a phone if need be. It has plain
  words for each clause, which whoever wrote the contract writes above it, and it says which clauses have none.
  Nothing checks those words, so next to them are the notation, what the original really answered to a few
  inputs, and what else the contract would accept.
- **Strength.** At L3 the gate says whether the contract allows only one answer. If no clause settles it, it asks
  Rattle about recorded inputs with answers that the original doesn't give, and about inputs made to have
  several good ones, with ties or in another order. One that proves is a wrong answer that the contract lets
  through. That can be right, as when a search may return any of several equal places, so it is a note and
  not a failure. Finding none isn't a proof that there is none, and on large specs Rattle often can't tell. It
  says so in both cases.
- **Mutants.** `mutate` swaps operators and literals in a copy of the port. It does so in each
  ported function and the functions of `src/lib.rt` that it calls. Each mutant must
  fail the recorded cases, or with `--proofs` at L3, fail to prove. One that **still proves**
  means the contract lets a wrong program through.

**What a pass doesn't cover.** A port is a library, and [Rattle's threat
model](https://github.com/anthropics/rattle/blob/main/rattle/docs/THREAT_MODEL.md) says that some
checks only run on a whole program, so a library that builds can still have a false contract.
Rely on a port's contract from a program that Rattle verified.

**`stress` looks at two things that no proof covers.** The gate doesn't run it, and its finding nothing proves nothing.

- **The stack.** "A program that overflows its stack immediately satisfies any contract", says that page. `stress`
  measures how much the port takes, on Linux, and grows each argument up to a million items to find the size that kills it.
- **Rattle's front end**, which turns the source into what the proof is about, and has known mistakes. `stress` builds the port
  with rustc too, gives both programs thousands of inputs that reach as many lines as it can, and cuts down each input that
  they differ on. It exits 1 if there is one. A mistake that both compilers share stays hidden, and a port with
  `std::simd` isn't compared, since rustc's stable release lacks that.

### Local dependencies

A change in a helper can change an answer even when the original file stays the same.
`bridge`, `contract review`, `contract lock` and `trust` name the local files that the original imports,
includes or shares a Go package with and that the lock doesn't cover. They read the source, so they miss
data files, imports made at run time and other packages. Before reviewing a multi-file port, select
the local files that affect it.

```sh
rattle-anything contract track port --auto --include data/table.bin
rattle-anything contract review port
rattle-anything --json contract review port
```

Each `track` replaces the selection for the whole port. Repeat `--include FILE` for
extra files relative to the current directory, or use it alone for an exact list.
`--clear` restores the default selection. The command leaves the lock untouched.
The user reviews and locks again after changing the selection. Existing ports keep
their original comparison until tracking is enabled.

`--auto` scans local sources and manifests at each check. It uses Cargo crates and
workspaces, Go modules and workspaces, JavaScript and TypeScript packages, Python
packages and C projects with a Makefile, Meson or CMake. For loose files it scans
siblings. It includes matching files even if they are never imported. It skips the
port directory, directory symlinks and common output and cache directories such as
`target`, `node_modules`, `.venv` and `dist`. It never runs the package manager.
Check the list for missing data, generated inputs, external modules and dynamic imports.
Pin third-party tools and libraries separately.

The lock and its signature cover the selection, paths and SHA-256 of the exact bytes.
Review shows added, modified and removed files (`result.dependencies` in JSON).
Changes invalidate saved comparisons and gate results. A missing explicit file
must be restored or removed from the selection before the user can lock again.

### When upstream changes

In a trusted checkout, run this on every pull request that updates an original
or its dependencies. It runs both the original and a Rust preview of the port,
so use a job without secrets or write permissions.

```sh
rattle-anything --json maintain port --output proposed
```

The command replays each unit's existing inputs, including hand-picked ones, against
the updated original. It compares the port with those fresh answers. The report lists
changed outcomes by case ID and gives examples of port mismatches. Exit 1 flags a
changed reference even if the sample answers are identical. It also flags changed
outcomes, mismatches, skipped comparisons or a lack of comparable inputs.
Exit 2 means the check could not finish, for example because the baseline is missing
or the contract itself changed.

Omit `--output` to check only. Otherwise give a new directory outside the scanned
sources. Keep it as a CI artifact even on exit 1. It contains proposed `cases*.jsonl`
with the same IDs, inputs and origins, plus `report.json`. Compare them with the
port's `.rattle-anything/` and inspect the upstream changes before adopting any file.
The command leaves existing recordings, the lock and saved gate results alone.

Fix mismatches, add cases for new behavior, and review the changed dependencies
with `contract review`. Only the user can decide whether to approve a new comparison.
A clean maintenance check covers the recorded inputs in preview. Run
`gate --runner rattle` for held-out checks, signature policy and proofs.

### A lock that only you can make

An agent that can edit a port can also lock an easier contract. It can't sign one, if you keep your key from it:

```sh
rattle-anything contract sign rattle/clamp-rt --key ~/.ssh/id_ed25519      # you agree, with your SSH key
rattle-anything gate rattle/clamp-rt --signers ~/.config/rattle-anything/signers
```

You sign the whole contract, its level, what it is compared with and all that you accepted. `signers` holds the public
keys that you trust, one to a line, such as your `id_ed25519.pub`, or OpenSSH's own `allowed_signers` format. With it,
the gate refuses a lock that none of those keys signed. `RATTLE_ANYTHING_SIGNERS` names the file for every command, the
MCP server included. The tool refuses a list inside the port's own repository, since whoever edits the port could edit
that too.

What makes it worth something is where the key and the list are:

- **A key that the agent can't use.** One in a security key asks for your touch (`ssh-keygen -t ed25519-sk`). One with a
  passphrase asks for that, but not while `ssh-agent` holds it. An agent that runs as you can use any other.
- **A gate that the agent doesn't run.** On its own machine it could change the list, the variable or this tool. In CI,
  take the list from the repository's settings, and review changes to the workflow itself:

  ```yaml
  - run: |
      echo "$KEYS" > "$RUNNER_TEMP/signers"
      rattle-anything gate rattle/clamp-rt --runner rattle --signers "$RUNNER_TEMP/signers"
    env:
      KEYS: ${{ vars.RATTLE_SIGNERS }}
  ```

For a key on another device, print the text with `contract sign DIR --print > lock.txt`, sign it there with
`ssh-keygen -Y sign -n rattle-anything -f KEY lock.txt`, and bring the signature back with
`contract sign DIR --signature lock.txt.sig`. All of this needs OpenSSH 8.1 or later.

A signature doesn't expire. Someone could put back an older contract that you signed for the same function, which your
repository's history shows.

### What a port rests on

`rattle-anything trust DIR` is one page on that: what Rattle proved, what only tests show, what a person agreed to and
signed, and what is taken on trust. It reports the recorded and held-out matches for each
unit, including any exclusions or timeouts.

`status` and `trust` check saved results against the contents of the port, proofs, specs,
generated harness and shell, build files, manifest, named originals and recordings. A
change or deletion makes earlier results stale. The CLI version is part of the check,
so rerun checks after upgrading. Changes to the machine or untracked external
dependencies can go undetected.
Run the gate yourself before relying on a result.

## Runners

| Runner | What it does | What it proves |
| --- | --- | --- |
| `rattle` | builds the harness and port with Rattle through Bazel, then `bazel build //:port` | behavior, and every proof |
| `unproved` | compiles the port and harness with Rattle's compiler step by step, as Rattle's bootstrap does, and links them with `--unproved`, without Bazel | behavior, in Rattle's dialect and semantics; no proofs |
| `preview` | strips contracts, ghost code, `prove!` and Rattle's marks, and compiles with rustc, overflow checks on | behavior only |
| `cmd:...` | any command that speaks the [wire format](#other-languages) | behavior only |

`auto`, the default, uses `rattle` when Bazel and a bootstrapped Rattle compiler are found
through `RATTLE_HOME` or `rattle-anything toolchain install`, which downloads Rattle's source and
a compiler already built from it. [Verifying ports with Rattle's toolchain](docs/verify-with-rattle.md)
sets that up step by step, and `rattle-anything explain proofs` collects what answered the
goals of the proved examples. Proofs take minutes to check, and bootstrapping Rattle yourself takes
4-6 hours, so the preview exists to get behavior right first, and proofs follow. Each port's `.bazelrc` shares a
disk cache (`~/.cache/rattle-anything/bazel`), so the standard library is proved once per
compiler rather than once per port, but each port's Bazel output still holds a copy of the
proved library, about 1.3 GB, or 7 GB for the first one: `bazel clean --expunge` in a finished
port gives it back. `unproved` needs the compiler but not Bazel: `RATTLE_COMPILER`, or the one in the Rattle folder, whose standard library
it compiles once per compiler into `~/.cache/rattle-anything` (`RATTLE_ANYTHING_CACHE` moves it).
The bootstrap's first stage is enough (`build/stage1/bootstrap`, about a third of the
bootstrap's time), so Rattle's own compiler can run a port's behavior long before proofs can be
checked.

A Rattle panic aborts the process with SIGILL, and there is no unwinding. Each harness reports
a failure by dying, and the runner marks the case that had no answer and restarts after it.

## A new program in Rattle

With no original to port, `rattle-anything run main.rs` builds a program with Rattle's compiler and
runs it, and `rattle-anything build main.rs` keeps the program. Both need only
`rattle-anything toolchain install`, not Bazel, and take seconds; `--release` optimizes. **No proof
is checked**, so nothing is proved about the program, and neither command has a part in the gate.
`rattle-anything explain writing` has what Rattle lacks next to Rust, what is slow, and how to prove
the parts that matter.

## Commands

| Command | What it does |
| --- | --- |
| `analyze [PATH]` | Ranks functions in Python, TS/JS, Rust, Go and C by readiness for Rattle, with a starting level and notes (IO, floats, loops, recursion, unsafe) and what each function uses that Rattle lacks, with what to do instead. |
| `bridge FILE FN [--level L] [--sig S] [--types DECL]` | Scaffolds the Rattle crate for one function, or a method as `Type.method`. `--all` ports every function in the file. `--into DIR` adds to an existing crate as another unit. `--program` ports a whole program instead. `--refresh DIR` regenerates the harness and BUILD files. |
| `maintain [DIR] [--output DIR]` | Replays old inputs against upstream and stages proposed answers for review. |
| `record [DIR] [--inputs FILE] [--unit U] [--args A] [--no-search]` | Runs the original on generated inputs, plus real ones from a JSONL file, and searches for inputs that reach more of its lines. Integer and `char` inputs include the numbers the original's source names, such as `0xD800`, each with its neighbours. |
| `bugs [DIR] [--cases N] [--inputs FILE] [--unit U] [--against FILE[:FN]]` | Where the original itself goes wrong, with the smallest input for each: what a port would copy unless you decide otherwise. `--against` compares it with a second implementation too. |
| `diff [DIR] [--runner R] [--unit U]` | Replays the recording against the port. |
| `lint [DIR]` | Rattle traps in the port, specs and BUILD file. |
| `contract review [DIR] [--unit U]` | The contract in plain words, to read before you lock it: what it promises, the original's answers to a few inputs, and wrong answers it would still accept. |
| `contract show\|lock\|check [DIR]` | Shows, locks or checks the contract. |
| `contract sign [DIR] --key KEY` | Signs the lock with your SSH key. `--print` and `--signature FILE` are for a key on another device. |
| `mutate [DIR] [--proofs] [--unit U] [--file src/rules.rt]` | Plants bugs in a function and direct helpers across declared source modules. Reports sites, samples and detections per file. One that still proves a contract fixing a total function's result is marked `same`: it computes the same function. |
| `evidence DIR FILE... --head SHA256 --signers FILE --report-signers FILE` | Checks the [signed history and current snapshot](SECURITY.md). |
| `gate [DIR] [--strict] [--signers FILE] [--junit FILE]` | Decides whether the port is done. Strict mode requires a trusted signed lock and Rattle. Use `--bundle FILE --report-key KEY` to sign a passing strict report. |
| `stress [DIR] [--cases N] [--inputs FILE] [--unit U] [--runner R]` | What the proofs leave out: inputs on which Rattle's build of the port and rustc's differ, and the size of argument at which the port runs out of stack. |
| `trust [DIR] [--signers FILE]` | One page on what the port's proofs rest on, and what they don't cover. |
| `prove [DIR] [--with CMD] [--rounds N] [--minutes M] [--code]` | Has a command, such as an AI, answer the goals that Rattle can't prove by itself, until the whole gate passes. Alone, it shows what the command would read. |
| `improve [DIR] [--at ARGS] [--note TEXT] [--with CMD] [--rounds N]` | Judges a rewrite of a proved port: keeps it if the whole gate passes and it is faster, and puts the last proved version back if not. Alone, it shows every try so far. |
| `level DIR LEVEL` | Changes the level a unit aims for. |
| `status [DIR]` | Where the port stands: each unit's recording and port, the last diff and gate, the lock, and the next step. |
| `run FILE [ARGS]`, `build FILE [-o OUT]` | Builds a new program with Rattle's compiler, without proofs, and runs or keeps it. `--release`, before `FILE`, optimizes. |
| `toolchain install\|status\|path` | Installs Rattle's source and compiler, checks them, or prints their folder. |
| `doctor [DIR]` | What this machine can do, and the command that fixes each missing piece. |
| `explain [TOPIC]` | `ladder`, `loop`, `wire`, `clauses`, `runners`, `gate`, `rules`, `proofs`, `writing`, `python`, `typescript`, `rust`, `c`, `go`. |
| `selftest` | Checks that the checks catch planted wrong ports. |
| `equivalent DIR FIRST SECOND [--domain TYPE] [--originals]` | Check equal outputs for two Rattle functions and optionally compare source-language runs. |
| `proof-library [--install DIR]` | Print reusable Rattle primitives or write a new source module. |
| `roundtrip DIR FIRST SECOND [--domain TYPE] [--show]` | Check a total left inverse with Rattle or preview the proposed theorem. |
| `verify-project [MANIFEST] [--run] [--strict] [--signers KEYS]` | Review a verification plan, then run each Rattle gate and host test. Reports verification gaps separately. |
| `mcp [--trusted]` | Serves embedded documentation over stdio. Full project tools require explicit trust. |
| `sandbox DIR -- ARGS...` | Runs the CLI on a disposable tree with networking disabled. See [limits and writer permissions](SECURITY.md). |
| `setup [--trusted]` | Adds the MCP server and the skill to your coding agents, or takes them out (`--remove`). `--trusted` gives them every MCP tool, not only the docs. |

Every command takes `--json`.

### Compare two implementations

Run `rattle-anything equivalent DIR first second --domain u8` for a total proof of equal results on the two Rattle functions. As for round trips, use `--show` to inspect the proposed theorem. The JSON flag `proved` applies only to the Rattle implementations.

For a trusted multi-unit project add `--originals` to run both original programs and both compiled ports. Use `bridge --into` to add the second unit. Both signatures must match the chosen input and output type. The comparison uses all boolean or 8-bit inputs, or a deterministic shared sample for larger domains. A failed comparison fails the command even when the Rattle theorem holds. This tests the originals under their configured harnesses. It does not prove that either compiler, runtime or translation is correct. See [the Python and Rust regression](tests/relations/cross.sh) for an example that catches a changed Python implementation.

Run `rattle-anything proof-library` to review the source of four reusable total functions covering byte complement, copying a byte slice, addition modulo 256 and range checks. `proof-library --install DIR` creates src/ra_library.rt and refuses to overwrite an existing file. Add `mod ra_library;` to src/lib.rt to use the module. Rattle checks its proofs in your project. Review changes to the contract before any new approval.

### Prove a round trip

In a trusted Rattle workspace, `rattle-anything roundtrip DIR encode decode` asks Rattle to prove a total function returning `decode(encode(input))` equals `input` on every value of the chosen domain. The default is u8. Use `--domain bytes` for borrowed byte slices with an owned byte vector result. Both functions must be defined in src/lib.rt. Their preconditions, result contracts and proofs must suffice for the composition. The theorem is in a module of its own, `ra_relation`, so a type of the port's that is called `u8` or `Vec` can't stand in for Rust's. Inspect the exact statement with `--show`. This only previews it.

The command checks a disposable copy of src, specs, lemmas and proofs with a standard library build rule. The JSON snapshot identifies these copied sources, the generated theorem and build rule. This is a separate theorem for the Rattle implementations. It gives no claim about an unported encoder or an external host. It does not approve a contract, replace the gate or prove the reverse direction. Run the reverse composition separately if both directions matter.

### Mutation coverage across modules

Use `mutate DIR --file src/rules.rt --proofs --runner rattle --json` to focus on a helper file. Omit --file to sample across reachable files. Discovery follows direct free-function calls and ordinary module paths including self, super and crate. It looks for a unique .rs or .rt file or mod file for each declared module. Aliases, method dispatch, macros, inline modules and unusual path syntax can hide calls. The counts describe mutation sites found by this scan. They do not measure executed lines. Each change is isolated in a copy. A sampled site may fail to compile or survive because the change has the same behavior.

### Verify multiple ports in one checkout

Save an inventory as `rattle-project.json` at the repository root. Each port directory must be inside that root. Set a minimum level for every port to catch accidental downgrades.

~~~json
{
  "version": 1,
  "components": [
    {"kind":"port", "name":"larger", "path":"examples/ports/larger-rt", "minimum":"correct"},
    {"kind":"test", "name":"host", "argv":["cargo","test","--locked"]},
    {"kind":"unverified", "name":"deployment", "reason":"managed by the operator"}
  ]
}
~~~

Preview with `rattle-anything verify-project`. Inspect the inventory, original programs and builds before running `rattle-anything verify-project --run --json` in a trusted checkout. This can execute arbitrary local code. Test arguments are passed directly from the inventory with its directory as the working directory. Test output goes to stderr. Use the CI job timeout to bound commands.

A run needs at least one successful Rattle gate and fails on any failing port or test. Test-only work and declared gaps appear separately. Each listed port uses the real Rattle runner. Results include the level, lock status, comparison counts and proof steps. The summary covers the inventory only. A plan can validate without running any proof. For release policies use `--run --strict --signers KEYS` to require a matching signed contract for every component and reject test-only components or gaps. This checks signatures and rechecks fingerprints after the run. Use a separate strict gate per port for signed evidence bundles.

### CI storage and build progress

A single-project runner can keep Bazel's workspace cache without making a second copy of the proved standard library.

```sh
rattle-anything doctor --ci --cache-mode local
rattle-anything bridge --refresh my-port --cache-mode local
rattle-anything gate my-port --runner rattle --cache-mode local --progress --json > gate.json
```

The optional CI preflight exits unsuccessfully if the proof toolchain is unavailable or estimated cold build space is missing or unknown. It checks the usual Bazel output location and the shared cache filesystem. Check custom Bazel output locations separately. Budget about 10 GiB free for one local workspace, or 16 GiB with a shared cache, including roughly 7 GiB for cached objects. These are conservative estimates for the pinned toolchain. Ordinary `doctor` still supports preview-only setups. Warm builds can need considerably less space.

Bridge and refresh default to shared storage. A gate without an override follows the generated workspace configuration. Explicit `--cache-mode local` or `--cache-mode shared` on the gate overrides it for that invocation. Progress streams Bazel diagnostics and elapsed seconds to stderr. Only enable it in logs where build paths and diagnostic details are appropriate.

`cache status` reports the shared Bazel entry count and bytes. `cache clean` previews deletion. Stop all builds and confirm the path points to your private cache before using `cache clean --apply`. It removes generated action and content records only. Workspace outputs, compiler installs and the unproved library cache are separate. Use Bazel's own clean command in a workspace to reclaim its local outputs.

### Verification reports in CI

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

### Proofs that an AI writes

A port that gives the right answers is half of the work. For the other half, Rattle asks for proofs where it can't find
them by itself, and those are slow to write by hand. `prove` has an AI write them:

```sh
rattle-anything prove DIR --with "COMMAND" --rounds 5
```

The command runs in the port's folder and reads on stdin what is still open, the facts that it may use, and what became
of its last try. It writes in `proofs/`. After each round Rattle looks at the result. If it is worse than before, the best
state so far comes back. It ends when the whole gate passes, or when the rounds are used up.

You don't have to trust what it writes, since Rattle checks it. What matters is that it can't move the goal: the contract,
the specs, the lock, the recordings and the code go back to what they were after every round (`--code` lets it change the
code too, but not the contract in it). `prove` never locks a contract. That is still yours to read and lock. The command
runs with your rights, though, so pick one that you trust with that. Without `--with`, `prove` prints what the command would
read, for any AI or person to work from.

[`bench/prove`](bench/prove#results) has 16 small ports to measure how well a given AI does. Claude Code proved 14 of them, for 15
to 156 cents each. The other two claims are false, by a mistake of mine that no test shows, and it said why.

### Code that rewrites itself

![Seven tries at counting primes faster. Four were kept, from 74 seconds down to 35 microseconds. Three were refused, one of which passes every test](examples/media/primes.png)

Once a port is proved, an AI can rewrite it as often as it likes, and nobody has to read the new code:

```sh
rattle-anything improve DIR --at '[1000000]'            # the proved port is version 1, timed on this input
# rewrite DIR/src and DIR/proofs, then:
rattle-anything improve DIR --note "Stop at the square root"
```

A rewrite is kept only if the whole gate passes, with Rattle's proofs and against the same locked contract, and it is
faster. If not, it goes to `versions/refused/` with the reason, and the last proved version comes back.
`--with "COMMAND" --rounds 10` has a command write each version, such as an AI on the command line. It runs in the port's
folder and reads on stdin what to do and what was tried. It runs with your rights, so pick one that you trust with that.

Rattle proves the answers. It doesn't prove the speed: `improve` measures that, on the one input that you give.
[See how the primes went.](examples/README.md#code-that-rewrites-itself)

### Whole programs

A command-line tool ports as a whole: stdin and arguments in, stdout and exit status out.

```sh
rattle-anything bridge wc.py --program --args "" --args "-l" --args "-w -c" --level total
rattle-anything record rattle/wc-rt          # runs `python3 wc.py ARGS < input` once per case
```

The original runs as a process for each case, so a program in any language works: the
extension picks Python, Node (JS or TS) or a Rust file that rustc compiles, and `--program-cmd
"ruby wc.rb"` names any other command. Inputs are texts that programs trip on (empty, no final
newline, blank lines, tabs and other whitespace, Unicode, CSV), each tried with every `--args`
list; `record --args "-c"` adds an argument list to the project and records with it, and
`record --inputs FILE` adds real inputs, one `[stdin, [args...]]` per line. When the original's
source names a flag (a string literal like `"-c"` or `"--words"`) that no list uses, `record`
and `mutate` name it and the command that adds it. They only suggest it: recording runs the
original, and a flag like `--delete` is yours to judge. A crash in the original is behavior to
match: a Python traceback is status 1, a Rust panic 101.

The port is one function, `fn wc(input: &str, args: &[String]) -> (String, u8)`, which climbs
the ladder like any other. `--bytes` makes it one of raw bytes, for a program whose input,
arguments or output needn't be UTF-8, and `--errors` adds what it prints on stderr, which is
otherwise not compared: `fn wc(input: &[u8], args: &[Vec<u8>]) -> (Vec<u8>, Vec<u8>, u8)`.

A generated shell, `shell/wc/`, reads stdin, calls the function and prints. `diff` and the gate replay
the recording through the function and through the built program end to end.

**From L1 up, Rattle proves the shell too, and so the whole program.** It is written over the system
calls that Rattle's standard library describes, with a contract and a proof that are generated with it:

| The port | What is proved of the program |
|---|---|
| L3, with `ensures { result ≡ specs.wc input.now args.now }` | When it exits, it has read all of its input, printed just what the spec says, and made no other system call |
| L1, L2 or another contract | It never panics, reads all of its input before it prints, and makes no other system call |
| L0, or with a `requires` | Nothing: the shell is plain Rust, and the gate says why |

If a read or a write fails, it exits with 74, as it does when a program of text gets bytes that aren't UTF-8.
The proof doesn't say that the program ends, since its input may never end. What the system calls do is taken
on trust. [`wc` and `grep`, proved this way.](examples/README.md#a-whole-program)

**A program that reads files** takes `--files`. Name them in the argument lists, and each case has a folder with files of
those names in it, some of them missing or folders themselves:

```sh
rattle-anything bridge grep.py --files --args "the a.txt b.txt" --args "-v the -" --level correct
```

The port has two functions. The first says which files the program reads, by its arguments alone, and the second gets
them, in that order, each with what it holds or with Linux's number for why it can't be read:

```rust
fn grep_files(args: &[Vec<u8>]) -> Vec<Vec<u8>>
fn grep(files: &[(Vec<u8>, Result<Vec<u8>, u16>)], args: &[Vec<u8>]) -> (Vec<u8>, Vec<u8>, u8)
```

`-` is stdin. The shell opens, reads and closes the files, and at L3 Rattle proves that it reads just those, whole and in
order, for reading only. It reads them all before it prints anything, holds them in memory, and doesn't write to files.
Neither function takes a `requires`: anyone can run a program on any file.

### Several functions in one crate

A module usually ports as a whole: functions that share structs, or call each other. Bridge
the first one, then add the rest with `--into`:

```sh
rattle-anything bridge inventory.rs take --out rattle/inventory-rt
rattle-anything bridge inventory.rs rotate --into rattle/inventory-rt
rattle-anything bridge geometry.py midpoint --into rattle/inventory-rt   # originals may mix languages
```

Or port every function and method of a file at once. Those whose signature can't be inferred
(a Python function without type hints, say) are listed with the reason. Give their
signatures with one `--sig` each, now or later with `--into`:

```sh
rattle-anything bridge geometry.py --all            # rattle/geometry-rt, one unit per function
rattle-anything bridge more.py --all --into rattle/geometry-rt
rattle-anything bridge colorsys.py --all \
    --sig "fn rgb_to_hsv(r: f64, g: f64, b: f64) -> (f64, f64, f64)" \
    --sig "fn hsv_to_rgb(h: f64, s: f64, v: f64) -> (f64, f64, f64)"
```

A method is named `Type.method`, from a Python class (a dataclass or named tuple, or any class
with `--types`), a TypeScript class, a Rust `impl` block or a Go type. The port is a free function named
after both, whose first parameter is the receiver: `bridge stack.rs Stack.push` makes
`fn stack_push(stack: &mut Stack, x: i32) -> bool`, `&mut` because the method changes it, so
the receiver's value after the call is compared too. A static method has no receiver.

Each function is a *unit*: its own `pub fn` in the one port file, its own recording
(`.rattle-anything/cases-NAME.jsonl`) and its own spec. Structs that units share are declared
once. `record`, `diff` and `mutate` work on every unit, or on one with `--unit NAME`; the gate
checks them all, and passes only if each does. One lock covers every unit's contract.

## Agents

`rattle-anything setup` connects the coding agents it finds: Claude Code, Codex, Cursor, Gemini
CLI and OpenCode. Each gets the MCP server in its user settings and the skill in its skills
folder. Restart the agent afterwards.

```sh
rattle-anything setup --dry-run           # what would change; writes nothing
rattle-anything setup                     # every agent found
rattle-anything setup --agent codex       # only this one; repeat for more
rattle-anything setup --remove            # takes the server and the skill out again
```

It changes only its own entry, and leaves the first version of each settings file beside it as
`<file>.rattle-anything.bak`. If it can't read a file (JSON with comments, say), it leaves the
file alone and prints the entry to paste. The skill's files are replaced by this version's,
unless the folder is a link. If you use the Claude Code plugin below, you don't need `setup`
for Claude Code.

Or connect an agent yourself:

- **Skill.** [`skills/rattle-anything`](skills/rattle-anything/SKILL.md) follows the Agent
  Skills format. It tells an agent the loop, the ladder and the rules, and points it at
  Rattle's own `rattle` and `antt` skills for the proof language.
- **MCP.** `rattle-anything mcp`, also declared in [`.mcp.json`](.mcp.json). By default it has only the docs, `explain`, and an agent with the skill runs the `rattle-anything` command for the rest. `rattle-anything setup --trusted`, or `mcp --trusted` in the settings, adds the other tools, which change files and run code as you: only you should turn them on.
- **Claude Code plugin.** This repository is a plugin marketplace:
  `/plugin marketplace add spenservalerga/Rattle-Anything`, then
  `/plugin install rattle-anything@rattle-anything`.

## Other languages

Python, TypeScript/JavaScript, Rust, Go and C originals are recorded by built-in harnesses: a
Go function is copied into a throwaway `main` package beside a generated harness, and a C file
is `#include`d by one (`explain go`, `explain c`). Both read the file's structs; a pointer to
one, a Go slice the body changes, or a C `(T *xs, size_t n)` pair is compared after the call,
and a Go method is bridged as `Type.Method`. A whole program in any language needs only
the command that runs it (`--program-cmd`). For a function in any other language, write a
small program that reads cases on stdin and answers on stdout in the
wire format, and pass it with `--original-cmd`:

```text
request    <id> TAB <arg> TAB ...       ints as decimal, bools t/f, strings x<hex>, lists [a,b],
response   <id> TAB ok TAB <value>      options n / s<v>, f64 d<16 hex digits of its bits>,
                                        chars c<n>, tuples (a,b), structs {a,b}, results k<v> / e<v>,
                                        enums v<variant index>{fields}
```

`rattle-anything explain wire` has the full format.

## Status

Version 0.19.0. What has been run:

- CI checks the CLI on Rust 1.88 and runs the unit and integration tests and the selftest
  on stable Rust. The preview tests cover eleven example ports and require every step
  that can run without Rattle to pass.
- `stress`, on all example ports but the two with `std::simd`: no difference between the compilers, on over 150,000 inputs,
  and no stack that grows. It does find a mistake in Rattle's compiler that its threat model lists, and the size that
  kills [a proved port that calls itself](examples/README.md#proved-and-it-still-dies).
- The warnings about what Rattle lacks, on parts of the standard libraries of Python and Go and on published packages. They
  read the text, so they can miss something, or be wrong about a name.
- `prove`, with Rattle, on `grep`'s proofs and with a script in the place of an AI. A real AI, Claude Code, was
  [measured on 16 small ports](bench/prove#results), once each. It proved 14, and said of the other two that they are false, which is so.
  The [local CPU pilot](bench/prove#local-cpu-pilot) tried two Qwen2.5-Coder models on four new tasks.
  With one attempt per task, neither model proved any of the four.
- `improve`, on the prime counter, with Rattle's proofs. Its loop, `--with`, has only been tried with small scripts, not
  yet with an AI on the command line.
- `setup`, with the real agents: Gemini CLI 0.74 and OpenCode 1.19 connect to the server, and
  Codex 0.179 and Claude Code 2.1 list it. Cursor hasn't been tried.
- Recording Python, TypeScript, Rust, Go and C functions and whole programs, and the preview
  runner, Go 1.22 included.
- Recording from libraries as they are published: every function that `bridge --all` ported from 18
  files of 11 packages in Python, Rust, Go and C, such as werkzeug, memchr, go-humanize, zlib and
  Go's `math/bits`.
- `bugs`, on 27 small originals in the five languages, most with a planted bug, and on functions of Go's and
  Python's standard libraries. It missed one planted bug, a read of memory that C never set.
- The search for inputs, on Go's `html.UnescapeString`: 200 recorded inputs reached 20 of its 78 lines without it, and 74
  with it. The other four need the name of an HTML entity, which is in another file.
- Bridging real code whole: Go's `unicode/utf8` (17 of 17 functions) and the `strsim` crate
  (the 10 with concrete types) record without changes to the originals.
- Generated specs, checked with Rattle's AnTT checker against Rattle's prelude.
- **Rattle's own toolchain, proofs included.** With compilers from Rattle's bootstrap (its
  second stage for the first runs, the finished compiler since) and Bazel 9.3.1,
  `gate --runner rattle` passes on:
  - the shipped `larger` example: the harness built through Bazel matches all 120 recorded
    cases and 100 held-out inputs, and `bazel build //:port` checks the proof with no axioms.
    A wrong port planted in its place fails the proof, with a counterexample.
  - four generated L3 projects, with specs and an invariant written as their task files say:
    `clamp` from Python (with a `requires` for the inputs where the original raises, accepted
    at the lock), a Rust counting loop, a two-unit crate with a struct changed through `&mut`,
    and a TypeScript function over two enums. `mutate --runner rattle` kills every mutant of
    the last three.
  - a string function at L3: Python's `s.count(" ")`, specified over the string's UTF-8
    bytes, with 89 of its 200 inputs non-ASCII.
  - the `wc` program at L0, its shell built through Bazel and replaying all 80 recorded runs,
    and at L1 (it can't panic). There the prover found that its counters could overflow as
    `i32`; they pass as `usize`, with a loop invariant that bounds them by the input's length.
  - `wc` again as a whole program at L3, shipped as `examples/ports/wc-rt`: Rattle proved it from the bytes that it
    reads to those that it prints, on stdout and stderr. All 400 recorded runs match, 97 of them on input that is not UTF-8.
  - `grep -F` as a whole program at L3, shipped as `examples/ports/grep-rt`: Rattle proved that it reads the files that
    its arguments name, just those and whole, and prints what the spec says of them. All 200 recorded runs match.
    `mutate --runner rattle --proofs --max 60` plants all 60 mutants there are. Five don't compile, and the proofs refuse
    the other 55, 6 of which the cases miss.
  - the whole of Go's `unicode/utf8`, 15 functions in one crate, shipped as `examples/ports/utf8-rt`, against a spec
    written from Unicode's rules rather than from the code. The proof is some 1,900 lines, 300 of which are
    about the spec itself: that decoding undoes encoding, and that `Valid` agrees with the UTF-8 of Rattle's own
    library. Rattle's `as` must fit, unlike Go's conversions, so the port masks before each cast.
    `mutate --runner rattle --proofs --max 10` plants 139 mutants, up to 10 in each function and what it calls, so
    some of them twice. The proofs refuse 137, 24 of which the cases miss. The other two are the same function: they
    turn `>` into `>=` where the code before has ruled out that the two are equal.
  - the QOI image format, shipped as `examples/ports/qoi-rt`, from its C reference code. The contract of `encode` says
    only that `decode` gives the picture back, that the file says the same of it, and how long the file can get, so nothing in
    it was copied from how C does that. The proof is some 1,100 lines, and holds for 32-bit machines too.
    `mutate --runner rattle --proofs --max 10` plants 30 mutants, and the proofs refuse them all, 4 of which the cases miss.
    A converter built on it, `examples/qoi`, makes files that another reader of the format, Pillow, opens as the same picture.
  - three functions from Python that make up Conway's Game of Life, up to a whole board's next
    generation, shipped as `examples/ports/life-rt`. The proof is a loop invariant and one lemma, and
    `mutate --runner rattle --proofs` plants 21 mutants, of which the cases and the proofs refuse all
    but one, which is the same function.
  - the same board's next generation, 256 cells at a time with words and vector instructions, shipped as
    `examples/ports/life-fast-rt`, against the same spec as the plain port. Its proof is some 750 lines.
    `mutate --runner rattle --proofs` plants 35 mutants; all but six are refused, and those six only
    choose the slower of two paths that give the same board.
  - `pack` and `unpack` for recordings of the game, shipped as `examples/ports/life-video-rt`: every
    recording comes back exactly, with a limit on the packed size that some recordings reach. Its proof
    adds some 1,000 lines to those of the fast port, which it uses. `mutate --runner rattle --proofs`
    plants all 89 mutants there are in the two functions and what they call. The cases catch 84. Rattle
    also refuses the proof for those and for three more, one doesn't compile, and one is the same function.
  - `pack`, `unpack` and the land's `ground` for worlds that grow from a seed, shipped as
    `examples/ports/world-rt`: every world comes back exactly, with limits on the packed size for a world with
    few changes and for any world. Its proof is some 1,000 lines.
    `mutate --runner rattle --proofs` plants all 112 mutants there are. Two don't compile, the proofs refuse
    the other 110, and the cases catch 108 of those.
  - `find`, `heartbeat`, `date` and `verify`, shipped as `examples/ports/museum-rt`, whose famous bugs are each
    refused. `mutate --runner rattle --proofs` plants 53 mutants. The cases catch them all, and the proofs refuse
    all but one: a binary search that splits its list at a third, which finds what it should all the same.
  - `qr`, which makes QR codes, and `mend`, which reads them although they are damaged, shipped as
    `examples/ports/qr-rt`: whoever reads a code gets the text back, for every text and level, and `mend` does as long
    as no more than a set part of each block is wrong. The proof is some 6,800 lines.
    `mutate --runner rattle --proofs --max 100` plants 100 of 661 mutants in `mend`, and the proofs refuse them all,
    22 of which the cases miss. Of 100 of the 652 in `qr` they refuse 86. Ten of the others are in the choice of a
    mask, which the contract leaves open, and four are the same function.

  - `count_primes`, shipped as `examples/ports/primes-rt` with each of its four versions, which `improve` kept, and the
    three tries that it refused. `mutate --runner rattle --proofs --max 40` plants 40 of 50 mutants in the fastest.
    The proofs refuse them all, 8 of which the cases miss.
  - `steer` and `fly`, shipped as `examples/ports/ship-rt`: a ship that starts at rest in the open and that `steer`
    guides never touches rock, for every cave, pilot and length of flight. The proof is some 600 lines.
    `mutate --runner rattle --proofs --max 60` plants 60 of some 70 mutants in each. The proofs refuse 119 of the 120,
    13 of which the cases miss, and the last is the same function.
    `examples/ports/ship-3d-rt` is the same in three directions, with a proof of some 700 lines. The same
    command plants 54 of 134 mutants there that compile. The proofs refuse 53, 4 of which the cases miss, and the last
    is the same function.

  - `position`, `largest` and `count_larger`, shipped as `examples/ports/any-type-rt`, each proved once for every type that
    has an equality, an order or an area. `mutate --runner rattle --proofs` plants all 15 mutants there are, and the
    proofs refuse them all, one of which the cases miss.

  Bazel also loads and analyzes the generated modules of a program with its shell, an enum
  port and a multi-unit port.
- `run` and `build`, with the installed compiler: 19 small programs, which also check what
  `explain writing` says Rattle has and lacks. The `Proofs` workflow repeats them.
- **Rattle's own compiler, without proofs.** With the stage-1 compiler of the bootstrap,
  the `unproved` runner builds and runs the shipped example (120 of 120 cases, the gate's
  behavior steps, mutation testing), and generated ports and harnesses from all six languages:
  Rust structs, enums and methods; Python and TypeScript structs and enums; Go strings,
  `Result`, `char`, tuples and slices; C structs behind pointers; and the `wc` program with
  its shell. Each harness compiled as generated, and every hand-written port matched.

What hasn't, yet:

- **Larger proofs.** Forty-one functions have been proved end to end at L3: the 15 of Go's `unicode/utf8`, the three of an image format, three that make
  up the Game of Life, a fast version of it, two that pack and unpack recordings of it, three
  that keep a world as its seed and changes, four famous for their bugs, one over strings, and three that
  work for any type, among others. So have two whole programs, a small `wc` and a small `grep -F`. One library has been
  proved whole, `unicode/utf8`, and it is a small one. No program longer than about two hundred lines has been.

Known limits: a whole program reads stdin and the files that its arguments name, not files that other files name. It writes no
files, and prints once it has read everything.
The wire format covers integers, `bool`, `f64`, `char`, `String`/`&str`,
`Vec<T>`/`&[T]`, `[T; N]`, tuples, `Option<T>`, `Result<T, E>`, plain structs, enums (no
generics) and `()`, for free functions and methods; `&mut` parameters are compared by their
final value. A generic function's port is generic too, and one that takes trait objects is generic over the trait: the
cases try one type, and the proof is for all. Objects that a function returns or changes, traits with type parameters
of their own, Go interfaces and IO need a wrapper. The preview can't compile code that
only Rattle has, such as `std::slot`, `&pin` or vectors (`std::simd`).

## License

MIT or Apache-2.0, at your option, except two originals and the ports derived from them:

- `examples/originals/utf8.go` and `examples/ports/utf8-rt` are Copyright 2009 The Go Authors under Go's
  BSD-3-Clause license ([`examples/originals/LICENSE-go`](examples/originals/LICENSE-go)).
- `examples/originals/qoi.h` and `examples/ports/qoi-rt` are Copyright 2021 Dominic Szablewski under the MIT license at
  the top of [`qoi.h`](examples/originals/qoi.h).

Rattle is Copyright Anthropic PBC under Apache-2.0; this project is independent and not
affiliated with Anthropic. The downloads have the licenses of the libraries in them, in `notices/`.

QR Code is a registered trademark of DENSO WAVE INCORPORATED.
