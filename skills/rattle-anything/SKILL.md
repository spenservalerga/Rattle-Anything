---
name: rattle-anything
description: Port Python, TypeScript/JavaScript, Rust, Go or C functions and whole programs to Rattle (Anthropic's verified, Rust-like language) and prove them with the rattle-anything CLI or MCP tools - analyze a repo, bridge one function at a time into a Rattle crate, record the original's behavior, write the port, diff it, climb the verification ladder (memory safe, panic-free, total, functionally correct), lock the contract, plant mutants and gate on matching behavior plus Rattle's checked proofs. Use when asked to port, rewrite or migrate code to Rattle, to verify or prove a function correct with Rattle, to plan which code to move to Rattle first, or to write, build or run a new program in Rattle.
license: MIT OR Apache-2.0
---

# Porting to Rattle with rattle-anything

rattle-anything gives you ground truth and a gate; you write the Rattle. Port one function at a
time, and call a port done only when `rattle-anything gate` passes. A gate passes only when
the port matches the original on recorded and held-out inputs, reaches the level it claims,
has no lint errors, Rattle's own build checks every proof, and the contract that those proofs
prove is the one the user locked.

Rattle's contracts and proofs are written in AnTT, a proof assistant, not in Rust. Before
writing any `requires`, `ensures`, spec or proof, read Rattle's own skills in its repository:
`skills/rattle/SKILL.md` (then `rattle/docs/GUIDE.md` once) and `skills/antt/SKILL.md`. This
page covers the workflow around them, not the proof language.

## The ladder

Pick the level with the user; `analyze` suggests one per function. Each level keeps the ones
below it, and a port can climb later (`rattle-anything level DIR LEVEL`).

| Level | File and marks | What Rattle proves | Your work |
| --- | --- | --- | --- |
| `safe` (L0) | `src/lib.rs`, Rust dialect | memory safety | write ordinary Rust; often free for Rust originals |
| `panic-free` (L1) | `src/lib.rt`, `#[never_panics]` | no overflow, bad index or panic | every `+`, `[i]`, `as` becomes a goal |
| `total` (L2) | `#[total]` | also always returns | loop invariants and measures |
| `correct` (L3) | `#[total]` + `ensures { result ≡ specs.f .. }` | result meets the spec for every input | a spec in AnTT, invariants, lemmas |

## The loop

```sh
rattle-anything doctor                         # what this machine can do (Rattle builds need hours of setup)
rattle-anything analyze .                      # rank candidates, with a starting level each
rattle-anything bridge FILE FN --level total   # scaffold rattle/FN-rt: port stub, harness, specs, proofs, TASK.md
rattle-anything record rattle/FN-rt            # ground truth: generated inputs (add --inputs real.jsonl)
rattle-anything bugs rattle/FN-rt              # where the original itself goes wrong: ask the user what the port does there
# write the port in rattle/FN-rt/src/lib.rt (or lib.rs at L0)
rattle-anything diff rattle/FN-rt --runner preview   # seconds: behavior only, contracts stripped
rattle-anything lint rattle/FN-rt              # Rattle traps: clauses, linear types, BUILD cheats
rattle-anything goals rattle/FN-rt             # what Rattle can't prove yet; --function NAME shows the facts
rattle-anything prove rattle/FN-rt             # the same with all you need to answer them; at the end, the verdict
rattle-anything diff rattle/FN-rt              # through Rattle's own build
rattle-anything mutate rattle/FN-rt --proofs   # planted bugs: each must fail the cases or the proof
rattle-anything contract review rattle/FN-rt   # the contract in plain words, for the user to read and lock
rattle-anything gate rattle/FN-rt              # done only when this passes
rattle-anything stress rattle/FN-rt            # what no proof covers: the stack, and mistakes of Rattle's compiler
rattle-anything improve rattle/FN-rt --at '[1000000]'   # then: keep a rewrite only if it is proved and faster
rattle-anything status rattle/FN-rt            # at any point: where the port stands, and the next step
```

To port a whole command-line program, `rattle-anything bridge FILE --program --args "-l"`:
the original runs once per case with stdin and arguments, and stdout plus exit status are
recorded. Port it as the function `fn NAME(input: &str, args: &[String]) -> (String, u8)`; the
generated `shell/NAME/` binary does the reading and printing, and `diff` and the gate run it too.
Add `--bytes` if the input, arguments or output needn't be UTF-8, and `--errors` if what it prints
on stderr matters. From L1 up Rattle proves the shell with the port, unless the port has a `requires`.
At L3, write the contract as `ensures { result ≡ specs.NAME input.now args.now }`: then the proof covers
what the whole program prints. The shell follows the port's clauses, so run `bridge --refresh DIR` after
you change them, and don't edit it: the lint refuses a shell that isn't the generated one.
If its arguments name files that it reads, add `--files` and name them there: `--args "the a.txt"`. Then port two functions:
`NAME_files(args)` says which files it reads (`-` is stdin), and `NAME(files, args)` gets them with what each holds, or the
number of the error, such as 2 for one that is missing. The proof of the program needs both clauses, `ensures { result ≡
specs.NAME_files args.now }` and `ensures { result ≡ specs.NAME files.now args.now }`, and neither may have a `requires`.
`record DIR --args "-c"` adds an argument list later. When `record` or `mutate` says the
source names flags that no list uses, read what each does before adding it: recording runs the
original, so leave out any that write, delete or reach the network.

To port several functions into one crate (they share structs or call each other), bridge the
first, then `rattle-anything bridge FILE FN --into rattle/FN-rt` for each of the others. Each is
a unit with its own `pub fn`, recording and spec (`bridge FILE --all` bridges every function of
a file that has an inferable signature at once, and lists the rest; give those one `--sig`
each); `record`, `diff` and `mutate` take `--unit
NAME` to work on one, and the gate checks every unit.

To prove a port, write in `proofs/` until `goals DIR` lists nothing, then run `prove DIR`, which runs the whole gate. If the
user wants another program to do it, `prove DIR --with CMD --rounds N` gives it the open goals on stdin, round after round,
and undoes whatever it changes outside `proofs/`. Never change the contract to get a proof through: that is the user's.

To make a proved port faster (L3, contract locked), run `improve DIR --at '[1000000]'` once to take it as version 1, on an
input that is slow. Then rewrite `src/` and `proofs/` in place and run `improve DIR --note "what is new"`. It keeps the
rewrite if the whole gate passes and it is faster; if not, it puts it in `versions/refused/` and the last proved version
back. A better method gains more than a tweak. `--with CMD --rounds N` has a command write each version.

Read `TASK.md` in the bridged folder first. Before porting, read the file for the original's
language in [languages/](languages/): [python.md](languages/python.md),
[typescript.md](languages/typescript.md), [rust.md](languages/rust.md), [go.md](languages/go.md),
[c.md](languages/c.md). They list the semantic
traps that make recorded cases differ (integer width, floor division, bytes vs code points).

For a new program with no original, use `rattle-anything run main.rs` and read
[writing.md](writing.md) (`explain writing`) first: what Rattle lacks, and that nothing is proved.
Rattle makes programs only for x86-64 Linux, so say so before you start on anything meant for a
phone, a Mac or Windows.

`rattle-anything explain <topic>` covers `ladder`, `loop`, `wire`, `clauses`, `runners`,
`gate` and `rules`. When `bazel build //:port` leaves goals open, read
[proofs.md](proofs.md) (`explain proofs`): invariants, teaching the default tactic, bit
operations, casts, and specs that prove.

## Runners

- `preview` strips contracts and ghost code and compiles with rustc, overflow checks on. Use
  it to get behavior right in seconds before proving. It never passes the gate.
- `rattle` builds through Bazel with Rattle's compiler, and the gate then runs
  `bazel build //:port` to check every proof. It needs Bazel and Rattle:
  `rattle-anything toolchain install` downloads its source and compiler (about 1 GB, so ask the
  user first), or `RATTLE_HOME` names a clone of github.com/anthropics/rattle that was bootstrapped.
- `unproved` builds with Rattle's compiler step by step and links with `--unproved`, without
  Bazel: Rattle's dialect and semantics, no proofs. The stage-1 bootstrap compiler is enough
  (`RATTLE_COMPILER=$RATTLE_HOME/rattle/build/stage1/bootstrap`). It never passes the gate
  either.
- `auto` (the default) picks `rattle` when the toolchain is there.

If Rattle's toolchain isn't available, say so plainly: you can bridge, record, lint and get
behavior right in preview, and the gate will report that proofs are unchecked. Never describe
a preview result as verified.

## Rules

- **Never get a pass by weakening the claim.** Don't weaken an `ensures` or the spec,
  strengthen a `requires`, lower the level, or add `proved = False`, `unproved`, `axioms`,
  `proves_on_build = False`, an `extern` contract, an AnTT `axiom`, or
  `panics_only_if { ⊤ }`. Lint and the gate refuse these. If a goal can't be proved, say which
  goal is open and why.
- **A `requires` must let in every input the original answers.** The gate's `requires` step has
  Rattle prove it for each recorded one. If it names inputs, weaken the `requires`. If the port
  can't take them, tell the user which and why: only they accept them (`--accept-refused N`).
- `bridge` and `contract review` name the original's local files that the lock wouldn't cover.
  For those, before review, use `contract track DIR --auto` and add
  `--include FILE` for local inputs outside the package scan. Each call replaces the
  selection across all units. Check the list in `contract review` with the user.
  Changing this selection changes what needs their approval.
- **The contract lock is the user's decision.** `rattle-anything contract lock` records the
  contract, `specs/`, `lemmas/`, the constants and types they name, and the original (its
  file, function and command) as reviewed, how many
  recorded inputs the port may leave out of its domain (`--accept-excluded N` where the
  original fails or times out, `--accept-refused N` where it answers), and any allowed axioms.
  The gate needs it from L1 up. Show the user the text of `contract review`
  whole, and let them run the lock. There is no MCP tool for it, on purpose.
  Signing it (`contract sign`) is theirs too: never use their SSH key, and never change the list of
  keys that `--signers` or `RATTLE_ANYTHING_SIGNERS` names. If the gate asks for a signature, stop and
  tell them. `trust DIR` has what the port rests on, to show them at the end.
  After the lock, don't edit the contract, the specs, the original or the lock; the gate
  compares them. Don't edit a recording either: the gate asks the original again.
- **Where the original fails, decide with the user.** An exception, an abort, or a value that
  doesn't fit the Rattle type: at L0 the port panics there too; from L1 up it can't panic, so
  it either leaves those inputs out with a `requires` (the user accepts the count) or returns
  `Option`/`Result`.
- **Don't copy the original's bugs without asking.** A recording takes what the original says for the truth. Run
  `bugs` before you write the port, and show the user what it found: a number that wrapped around, a read past the
  end of a list, an endless loop. They decide whether to fix the original and record again, to keep what it does,
  or to leave the input out. Don't fix the original on your own. Finding nothing doesn't prove that it's right.
  If there is a second implementation, `bugs DIR --against FILE[:FUNCTION]` lists where the two differ.
- **Say early what Rattle lacks.** `analyze` and `bridge` list what the original uses that Rattle has nothing for, such as a
  package, regular expressions or `async`, and what to do instead. Settle that with the user before you write the port.
  They read the text, so look for more yourself.
- **Run `stress` once the gate passes.** No proof covers the stack: a function that calls itself for each item can be proved
  right and die on a long list. Write a loop instead, or tell the user the size. If Rattle's build and rustc's
  differ, show the user the input and write that line in another way.
- **Read what the inputs don't reach.** `record` and `bugs` list the original's lines that no input ran, and the
  recording says nothing about those. Work out from the source what gets there and add it with `--inputs FILE`, or tell
  the user that nothing can.
- **Write the contract in plain words too.** Put a `//` comment right above each clause, and a `--` comment above
  each definition in `specs/`, that says what it means to someone who can't read AnTT: what they can count on,
  not the notation read aloud. Say what surprises, such as an answer for an empty list. Nothing checks these
  words, so a wrong one misleads the user into locking: read each against its clause again before you show it.
  `contract review` lists the parts without words, and exits 1 until there are none.
- **Tell the user about room.** If `contract review` or the gate's `strength` step says that the contract accepts an
  answer the original doesn't give, show them that example and ask whether it is fine. If it isn't,
  strengthen the contract before the lock.
- **A contract can be too weak and still prove.** Run `mutate --proofs` at L3. A mutant that
  STILL PROVES means the contract lets a wrong body through: strengthen it and ask the user to
  relock. A mutant missed by cases means the recording is thin: record more inputs. A mutant
  marked `same` proves a contract of the form `ensures { result ≡ .. }` on a `#[total]`
  function, so it computes the same function and needs nothing.
- **Don't edit `harness/` or the BUILD files.** The gate takes only the generated ones, and
  `bridge --refresh DIR` writes them again. The port's `BUILD.bazel` may add `large = True`,
  `threads`, `proof_megabytes` or `fuel`, each on its own line, when a proof needs more room.
- **Keep the spec independent of the port.** Write what the original returns, as plainly as
  possible, not the port's algorithm. A spec that restates the code proves nothing useful.

## Tools

Run the `rattle-anything` command in a shell. By default `rattle-anything mcp` provides only
embedded documentation via `explain`. Only the user should enable the other MCP tools, with
`rattle-anything setup --trusted`. That allows file changes and arbitrary
commands. When enabled, the MCP tools are `analyze`, `bridge`,
`record`, `bugs`, `diff`, `lint`, `goals`, `prove`, `contract` (show only), `review`, `mutate`, `gate`, `stress`, `improve`, `raise_level`, `doctor`,
`explain`. `bridge` takes `into` to add a unit and `all` for a whole file; `record`, `bugs`, `diff`, `mutate` and `stress` take `unit`. If neither is available, ask the user to install it:
`cargo install rattle-anything-cli` (the command it installs is `rattle-anything`), then
`rattle-anything setup` to add the documentation server, then restart the agent.

Languages without a built-in harness (Java, Ruby...) can still be ported: a whole program
needs only `--program-cmd "ruby tool.rb"`, and for a function, write a small
program that speaks the wire format (`rattle-anything explain wire`) and pass it as
`bridge --original-cmd "./harness" --sig "fn f(x: u32) -> u32"`.

## Limits

The wire format covers integers, `bool`, `f64`, `char`, `String`/`&str`, `Vec<T>`/`&[T]`,
`[T; N]`, tuples, `Option<T>`, `Result<T, E>`, plain structs (named fields of these types),
enums (unit, tuple and struct variants, no generics), `&T` of any of them, and `()`. A `&mut`
parameter is compared by its final value as well as the return value. Structs and enums are
read from Rust, Python dataclasses, named tuples and `Enum` classes, and TypeScript
interfaces, classes, `enum`s and string-literal unions; give others with
`--types "struct P { x: i32 }"` or `--types "enum Dir { Up, Down }"`. When every input can be
recorded (a few enums and bools), the recording holds them all and nothing is held out.
Methods are bridged as `Type.method` (Python, TypeScript, Rust, Go): the port is a free function
`type_method` whose first parameter is the receiver (`&mut` if the method changes it).
A generic function (Rust, Go, Python's `TypeVar` and `def f[T]`, TypeScript's `<T>`) gets a generic port. One
type stands in for `T` in the recorded cases, `u8` unless you say `--types "type T = String"`; the proof is for every
type that has the bounds. A function that takes trait objects (`&dyn Shape`, `&[Box<dyn Shape>]`, or a
base class or interface in Python and TypeScript) gets a port that is generic over the trait, `S: Shape`, with an enum
`AnyShape` of the original's types for lists that mix them: Rattle can't prove that a call through `dyn` ends once
its trait has a contract. The original is still run with its own objects. Say both to the user: what the cases tried, and what
the proof covers. `explain rust` has the details.
A trait object that is returned or `&mut`, a Go interface, a trait or type with parameters of its own, and IO need a
wrapper function with a plain signature, or a whole-program port. C and Go originals take a narrower set (scalars, strings, slices, the
file's structs and pointers to them; Go errors and result lists): see languages/c.md and
languages/go.md.
