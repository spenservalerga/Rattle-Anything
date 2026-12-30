# What the gate checks

[All docs](README.md)

This is the shipped example, [`examples/ports/larger-rt`](../examples/ports/larger-rt), at L3,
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

## Why each check is there

A proof is only as good as the claim it proves. Rattle's own skill for agents warns: "Never get
a pass by weakening a contract, strengthening a `requires`, or adding `proved = False`,
`unproved` or `axioms`", and "A contract can be too weak and still prove." Rattle Anything
turns those warnings into checks:

### The contract

- **Contract lock.** `contract lock` hashes the function's marks, header and clauses, the
  crate's inner attributes, the constants and types that those name, and the files of `specs/`
  and `lemmas/`. It also covers the original: its file, function and command. Afterwards the
  gate refuses any change, an edit to the lock itself included, and shows the diff. Every
  level that proves something (L1 and up) needs a lock. Locking is your decision: the MCP
  server has no tool for it. The lock alone doesn't say who made it: anyone who can write
  `rattle-anything.json` can run `contract lock`, so review changes to it like code, or
  [sign it](contracts.md#a-lock-that-only-you-can-make). To cover other files in the original's package, [select
  dependencies](contracts.md#files-that-the-original-uses) before locking.
- **Domain.** Where the original raises, or returns a value that doesn't fit the Rattle type
  (a Python int past `i64`), a port at L1 and up can't panic. It leaves those inputs out with a
  `requires`, or returns `Option`/`Result`. The gate counts them, with any where the original
  timed out, and you accept the count in the lock.
- **Requires.** A `requires` that leaves out inputs the original answers proves less than it
  seems. For each recorded input that the original answers, the gate has Rattle prove that the
  port may be called with it, and fails unless you accepted the ones that don't prove
  (`contract lock --accept-refused N`).
- **Strength.** At L3 the gate says whether the contract allows only one answer. If no clause settles it, it asks
  Rattle about recorded inputs with answers that the original doesn't give, and about inputs made to have
  several good ones, with ties or in another order. One that proves is a wrong answer that the contract lets
  through. That can be right, as when a search may return any of several equal places, so it is a note and
  not a failure. Finding none isn't a proof that there is none, and on large specs Rattle often can't tell. It
  says so in both cases.
- **Contract review.** `contract review` is a page to read before you lock, on a phone if need be. It has plain
  words for each clause, which whoever wrote the contract writes above it, and it says which clauses have none.
  Nothing checks those words, so next to them are the notation, what the original really answered to a few
  inputs, and what else the contract would accept.

### The proofs

- **Generated build files.** The gate takes only the build files and harness that the tool
  itself writes, so no spelling of `proved = False` skips a proof. `bridge --refresh` writes
  them again. A port may add axioms that you allowed in the lock, and `large`, `threads`,
  `proof_megabytes` or `fuel`, which give the prover more room.
- **Lint.** 20 rules (`rattle-anything explain rules`). The gate refuses errors such as a build file that isn't the
  generated one, an `extern` block whose contract becomes an axiom, an AnTT `axiom`, `requires { ⊥ }`, `panics_only_if {
  ⊤ }`, and a clause pattern like `Some LIMIT ↦` that binds a new variable instead of comparing with the constant. Other
  rules flag Rust habits that fail in Rattle: `xs.len()` in a clause, a `&` parameter without `.now`, linear structs,
  `Box<dyn S>` without `+ Drop`, iterator chains in total code.
- **Mutants.** `mutate` swaps operators and literals in a copy of the port. It does so in each
  ported function and the functions of `src/lib.rt` that it calls. Each mutant must
  fail the recorded cases, or with `--proofs` at L3, fail to prove. One that **still proves**
  means the contract lets a wrong program through.

### The behavior

- **Recording.** The gate asks the original for every recorded answer again, so an edited or
  outdated recording fails.
- **What the inputs reach.** `record` and `bugs` watch which lines of the original run, keep the inputs that reach new
  ones, and grow more from those, with words and numbers from the source. That finds a bug behind a check that no random
  input passes. Both say which lines were never reached, so you know what the recording is silent about. With
  `bugs --against FILE` each input also goes through a second implementation, in any of the five languages, and any
  difference is listed. A line that ran isn't a line that is right, so finding nothing still proves nothing.
- **The original's own bugs.** A port that matches its original has its bugs too, and a recording can't tell. `bugs`
  runs the original on edge cases, random inputs and the recorded ones, twice, and lists where it crashes, hangs,
  refuses, changes an argument, or doesn't give the same answer again. In C it also sees numbers that wrap around,
  reads and writes outside an array and other undefined behavior, through the compiler's sanitizers, and in Go
  numbers that wrap around, in a rewritten copy. Each comes with its line and the smallest input found. You decide
  whether to fix the original, keep what it does or leave the input out. `contract review` shows what it found on
  the recorded inputs.
- **Held-out inputs.** `gate --held-out N` tries up to N distinct inputs per unit that the recording doesn't have. It removes
  duplicates across both generators and the recording. If room remains, it walks small finite domains (up to
  65,536 combinations). For example, after recording 200 distinct byte values, the default
  budget of 100 covers the 56 remaining values exactly once.

## Mutants in more than one file

`mutate` samples across the files that the port reaches. To look at one helper file:

```sh
rattle-anything mutate DIR --file src/rules.rt --proofs --runner rattle --json
```

- It follows direct calls of free functions and ordinary module paths, `self`, `super` and `crate` included, and looks
  for one `.rs` or `.rt` file, or `mod` file, for each declared module. Aliases, method calls, macros, inline modules
  and unusual paths can hide a call from it.
- The counts are the places for a mutant that this scan found. They don't measure which lines ran.
- Each change is made in a copy. One may fail to compile, or survive because the code still does the same.

## What a pass doesn't cover

A port is a library, and [Rattle's threat
model](https://github.com/anthropics/rattle/blob/main/rattle/docs/THREAT_MODEL.md) says that some
checks only run on a whole program, so a library that builds can still have a false contract.
Rely on a port's contract from a program that Rattle verified.

### The stack and the compiler

`stress` looks at two things that no proof covers. The gate doesn't run it, and its finding nothing proves nothing.

- **The stack.** "A program that overflows its stack immediately satisfies any contract", says the threat model. `stress`
  measures how much the port takes, on Linux, and grows each argument up to a million items to find the size that kills it.
- **Rattle's front end**, which turns the source into what the proof is about, and has known mistakes. `stress` builds
  the port with rustc too, gives both programs thousands of inputs that reach as many lines as it can, and cuts down
  each input that they differ on. It exits 1 if there is one. A mistake that both compilers share stays hidden, and a
  port with `std::simd` isn't compared, since rustc's stable release lacks that.

## What a port rests on

`rattle-anything trust DIR` is one page on that: what Rattle proved, what only tests show, what a person agreed to and
signed, and what is taken on trust. It reports the recorded and held-out matches for each
unit, including any exclusions or timeouts.

`status` and `trust` check saved results against the contents of the port, proofs, specs, generated harness and shell,
build files, manifest, named originals and recordings. A change or deletion makes earlier results stale. The CLI version
is part of the check, so rerun checks after upgrading. Changes to the machine or untracked external dependencies can go
undetected. Run the gate yourself before relying on a result.
