# Commands and runners

[All docs](README.md)

## Commands

Every command takes `--json`, and `rattle-anything COMMAND --help` has all of its options.

### Start a port

| Command | What it does |
| --- | --- |
| `analyze [PATH]` | Ranks functions in Python, TS/JS, Rust, Go and C by readiness for Rattle, with a starting level and notes (IO, floats, loops, recursion, unsafe) and what each function uses that Rattle lacks, with what to do instead. |
| `bridge FILE FN [--level L] [--sig S] [--types DECL]` | Scaffolds the Rattle crate for one function, or a method as `Type.method`. `--all` ports every function in the file. `--into DIR` adds to an existing crate as another unit. `--program` ports a whole program instead. `--refresh DIR` regenerates the harness and BUILD files. |
| `record [DIR] [--inputs FILE] [--unit U] [--args A] [--no-search]` | Runs the original on generated inputs, plus real ones from a JSONL file, and searches for inputs that reach more of its lines. Integer and `char` inputs include the numbers the original's source names, such as `0xD800`, each with its neighbours. |
| `bugs [DIR] [--cases N] [--inputs FILE] [--unit U] [--against FILE[:FN]]` | Where the original itself goes wrong, with the smallest input for each: what a port would copy unless you decide otherwise. `--against` compares it with a second implementation too. |

### Work on it

| Command | What it does |
| --- | --- |
| `diff [DIR] [--runner R] [--unit U]` | Replays the recording against the port. |
| `lint [DIR]` | Rattle traps in the port, specs and BUILD file. |
| `goals [DIR] [--function NAME]` | What Rattle can't prove yet, in seconds. It isn't a verdict: the gate's build is. |
| `prove [DIR] [--with CMD] [--rounds N] [--minutes M] [--code]` | Has a command, such as an AI, answer the goals that Rattle can't prove by itself, until the whole gate passes. Alone, it shows what the command would read. |
| `level DIR LEVEL` | Changes the level a unit aims for. |
| `status [DIR]` | Where the port stands: each unit's recording and port, the last diff and gate, the lock, and the next step. |

### Agree to its contract

| Command | What it does |
| --- | --- |
| `contract review [DIR] [--unit U]` | The contract in plain words, to read before you lock it: what it promises, the original's answers to a few inputs, and wrong answers it would still accept. |
| `contract show\|lock\|check [DIR]` | Shows, locks or checks the contract. |
| `contract sign [DIR] --key KEY` | Signs the lock with your SSH key. `--print` and `--signature FILE` are for a key on another device. |

### Judge it

| Command | What it does |
| --- | --- |
| `gate [DIR] [--strict] [--signers FILE] [--junit FILE]` | Decides whether the port is done. Strict mode requires a trusted signed lock and Rattle. Use `--bundle FILE --report-key KEY` to sign a passing strict report. |
| `mutate [DIR] [--proofs] [--unit U] [--file src/rules.rt]` | Plants bugs in a function and direct helpers across declared source modules. Reports sites, samples and detections per file. One that still proves a contract fixing a total function's result is marked `same`: it computes the same function. |
| `stress [DIR] [--cases N] [--inputs FILE] [--unit U] [--runner R]` | What the proofs leave out: inputs on which Rattle's build of the port and rustc's differ, and the size of argument at which the port runs out of stack. |
| `trust [DIR] [--signers FILE]` | One page on what the port's proofs rest on, and what they don't cover. |
| `evidence DIR FILE... --head SHA256 --signers FILE --report-signers FILE` | Checks the [signed history and current snapshot](../SECURITY.md). |
| `verify-project [MANIFEST] [--run] [--strict] [--signers KEYS]` | Review a verification plan, then run each Rattle gate and host test. Reports verification gaps separately. |

### After it passes

| Command | What it does |
| --- | --- |
| `improve [DIR] [--at ARGS] [--note TEXT] [--with CMD] [--rounds N]` | Judges a rewrite of a proved port: keeps it if the whole gate passes and it is faster, and puts the last proved version back if not. Alone, it shows every try so far. |
| `maintain [DIR] [--output DIR]` | Replays old inputs against upstream and stages proposed answers for review. |
| `equivalent DIR FIRST SECOND [--domain TYPE] [--originals]` | Check equal outputs for two Rattle functions and optionally compare source-language runs. |
| `roundtrip DIR FIRST SECOND [--domain TYPE] [--show]` | Check a total left inverse with Rattle or preview the proposed theorem. |
| `proof-library [--install DIR]` | Print reusable Rattle primitives or write a new source module. |

### New programs

| Command | What it does |
| --- | --- |
| `run FILE [ARGS]`, `build FILE [-o OUT]` | Builds a new program with Rattle's compiler, without proofs, and runs or keeps it. `--release`, before `FILE`, optimizes. |

### This machine and your agents

| Command | What it does |
| --- | --- |
| `doctor [DIR]` | What this machine can do, and the command that fixes each missing piece. |
| `toolchain install\|status\|path` | Installs Rattle's source and compiler, checks them, or prints their folder. |
| `cache status\|clean` | Reports what [the shared Bazel cache](ci.md#storage-and-build-progress) holds, or previews and removes its entries. |
| `setup [--trusted]` | Adds the MCP server and the skill to your coding agents, or takes them out (`--remove`). `--trusted` gives them every MCP tool, not only the docs. |
| `mcp [--trusted]` | Serves embedded documentation over stdio. Full project tools require explicit trust. |
| `sandbox DIR -- ARGS...` | Runs the CLI on a disposable tree with networking disabled. See [limits and writer permissions](../SECURITY.md). |
| `selftest` | Checks that the checks catch planted wrong ports. |
| `explain [TOPIC]` | `ladder`, `loop`, `wire`, `clauses`, `runners`, `gate`, `rules`, `proofs`, `writing`, `python`, `typescript`, `rust`, `c`, `go`. |

## Runners

| Runner | What it does | What it proves |
| --- | --- | --- |
| `rattle` | builds the harness and port with Rattle through Bazel, then `bazel build //:port` | behavior, and every proof |
| `unproved` | compiles the port and harness with Rattle's compiler step by step, as Rattle's bootstrap does, and links them with `--unproved`, without Bazel | behavior, in Rattle's dialect and semantics; no proofs |
| `preview` | strips contracts, ghost code, `prove!` and Rattle's marks, and compiles with rustc, overflow checks on | behavior only |
| `cmd:...` | any command that speaks the [wire format](languages.md#functions-in-any-other-language) | behavior only |

`auto`, the default, uses `rattle` when it finds Bazel and Rattle's compiler, through `RATTLE_HOME` or
`rattle-anything toolchain install`, which downloads Rattle's source and a compiler already built from it.
[Verifying ports with Rattle's toolchain](verify-with-rattle.md) sets that up step by step.

**Why there is a preview.** Proofs take minutes to check, and bootstrapping Rattle yourself takes 4-6 hours. The preview
gets the behavior right first, and proofs follow.

**What `rattle` stores.** Each port's `.bazelrc` shares a disk cache (`~/.cache/rattle-anything/bazel`), so the standard
library is proved once per compiler rather than once per port. Each port's Bazel output still holds a copy of the
proved library, about 1.3 GB, or 7 GB for the first one: `bazel clean --expunge` in a finished port gives it back.

**What `unproved` needs.** The compiler but not Bazel: `RATTLE_COMPILER`, or the one in the Rattle folder. It compiles the
standard library once per compiler into `~/.cache/rattle-anything` (`RATTLE_ANYTHING_CACHE` moves it). The bootstrap's first
stage is enough (`build/stage1/bootstrap`, about a third of the bootstrap's time), so Rattle's own compiler can run a
port's behavior long before proofs can be checked.

**When a port panics.** A Rattle panic aborts the process with SIGILL, and there is no unwinding. Each harness reports
a failure by dying, and the runner marks the case that had no answer and restarts after it.

## A new program in Rattle

With no original to port, `rattle-anything run main.rs` builds a program with Rattle's compiler and
runs it, and `rattle-anything build main.rs` keeps the program. Both need only
`rattle-anything toolchain install`, not Bazel, and take seconds; `--release` optimizes. **No proof
is checked**, so nothing is proved about the program, and neither command has a part in the gate.
`rattle-anything explain writing` has what Rattle lacks next to Rust, what is slow, and how to prove
the parts that matter.
