# What has been run, and what hasn't

[All docs](README.md)

This is for version 0.19.2.

## Ports that Rattle proved

`gate --runner rattle` passes on each of these, proofs included, with compilers from Rattle's bootstrap (its second stage for
the first runs, the finished compiler since) and Bazel 9.3.1. The [examples page](../examples/README.md) shows most of them.

In `examples/ports`:

- **`larger-rt`**: the larger of two bytes, against all 120 recorded cases and 100 held-out inputs, with no axioms. A
  wrong port in its place fails the proof, with a counterexample.
- **`utf8-rt`**: the whole of Go's `unicode/utf8`, 15 functions in one crate, against a spec written from Unicode's
  rules rather than from the code. Rattle's `as` must fit, unlike Go's conversions, so the port masks before each cast.
  The proof has some 1,900 lines, 300 of them about the spec itself: that decoding undoes encoding, and that `Valid`
  agrees with the UTF-8 of Rattle's own library.
- **`qoi-rt`**: the QOI image format, from its C reference code. The contract of `encode` says only that `decode` gives
  the picture back, that the file says the same of it, and how long the file can get, so nothing in it was copied from
  how C does that. A converter built on it, `examples/qoi`, makes files that another reader of the format, Pillow, opens
  as the same picture. The proof has some 1,100 lines, and holds for 32-bit machines too.
- **`qr-rt`**: `qr` makes QR codes, and `mend` reads them although they are damaged: whoever reads a code gets the text
  back, for every text and level, and `mend` does as long as no more than a set part of each block is wrong. The proof
  has some 6,800 lines.
- **`life-rt`**: three functions from Python that make up Conway's Game of Life, up to a whole board's next generation.
  The proof is a loop invariant and one lemma.
- **`life-fast-rt`**: the same board's next generation, 256 cells at a time with words and vector instructions, against
  the same spec as the plain port. The proof has some 750 lines.
- **`life-video-rt`**: `pack` and `unpack` for recordings of the game: every recording comes back exactly, with a limit
  on the packed size that some recordings reach. The proof has some 1,000 lines more than the fast port's, which it
  uses.
- **`world-rt`**: `pack`, `unpack` and the land's `ground` for worlds that grow from a seed: every world comes back
  exactly, with limits on the packed size for a world with few changes and for any world. The proof has some 1,000
  lines.
- **`ship-rt`**: `steer` and `fly`: a ship that starts at rest in the open and that `steer` guides never touches rock,
  for every cave, pilot and length of flight. The proof has some 600 lines.
- **`ship-3d-rt`**: the same in three directions. The proof has some 700 lines.
- **`leaves-rt`**: `clear`: two leaf triangles that it says yes to never touch, at any moment and in any wind of a formula, and
  it has to say yes to those that are well apart. The proof has some 2,200 lines, most of them about real numbers.
- **`museum-rt`**: `find`, `heartbeat`, `date` and `verify`, whose famous bugs are each refused.
- **`primes-rt`**: `count_primes`, with each of its four versions, which `improve` kept, and the three tries that it refused.
- **`any-type-rt`**: `position`, `largest` and `count_larger`, each proved once for every type that has an equality, an
  order or an area.
- **`wc-rt`**: `wc` as a whole program, from the bytes that it reads to those that it prints, on stdout and stderr. All
  400 recorded runs match, 97 of them on input that is not UTF-8.
- **`grep-rt`**: `grep -F` as a whole program: it reads the files that its arguments name, just those and whole, and
  prints what the spec says of them. All 200 recorded runs match.

Ports that aren't shipped passed too:

- Four generated L3 projects, with specs and an invariant written as their task files say:
  `clamp` from Python (with a `requires` for the inputs where the original raises, accepted
  at the lock), a Rust counting loop, a two-unit crate with a struct changed through `&mut`,
  and a TypeScript function over two enums. `mutate --runner rattle` kills every mutant of
  the last three.
- A string function at L3: Python's `s.count(" ")`, specified over the string's UTF-8
  bytes, with 89 of its 200 inputs non-ASCII.
- `wc` at L0, its shell built through Bazel and replaying all 80 recorded runs,
  and at L1 (it can't panic). There the prover found that its counters could overflow as
  `i32`; they pass as `usize`, with a loop invariant that bounds them by the input's length.

Bazel also loads and analyzes the generated modules of a program with its shell, an enum
port and a multi-unit port.

## Bugs planted in them

`mutate --runner rattle --proofs` plants small bugs in a port, and builds each. "Missed by the cases" are those that the
proofs refuse although every recorded case passes.

| Port | Planted | Refused by the proofs | Missed by the cases |
| --- | ---: | ---: | ---: |
| `utf8-rt` | 139 | 137 | 24 |
| `qoi-rt` | 30 | 30 | 4 |
| `qr-rt`, `mend` | 100 of 661 | 100 | 22 |
| `qr-rt`, `qr` | 100 of 652 | 86 | not counted |
| `life-fast-rt` | 35 | 29 | not counted |
| `life-video-rt` | 89 (all) | 87 | 3 |
| `world-rt` | 112 (all) | 110 | 2 |
| `ship-rt` | 120 | 119 | 13 |
| `ship-3d-rt` | 54 | 53 | 4 |
| `leaves-rt` | 87 (all) | 85 | 29 |
| `museum-rt` | 53 | 52 | 0 |
| `primes-rt`, the fastest | 40 of 50 | 40 | 8 |
| `any-type-rt` | 15 (all) | 15 | 1 |
| `grep-rt` | 60 (all) | 55 | 6 |

Those that the proofs didn't refuse:

- `utf8-rt`: 2 are the same function: they turn `>` into `>=` where the code before has ruled out that the two are equal.
- `qr-rt`, `qr`: 10 are in the choice of a mask, which the contract leaves open, and 4 are the same function.
- `life-fast-rt`: 6 only choose the slower of two paths that give the same board.
- `life-video-rt`: 1 doesn't compile, and 1 is the same function.
- `world-rt`: 2 don't compile.
- `ship-rt`: 1 is the same function.
- `ship-3d-rt`: 1 is the same function.
- `leaves-rt`: 2 are the same function: the larger or the smaller of two equal numbers.
- `museum-rt`: 1 is a binary search that splits its list at a third, which finds what it should all the same.
- `grep-rt`: 5 don't compile.

In `life-rt` the cases and the proofs together refuse 20 of 21, and the last is the same function.

Where it doesn't say all, `--max` limited how many were planted. `utf8-rt` and `qoi-rt` had up to 10 in each function
and what it calls, so some of `utf8-rt`'s are there twice. `ship-rt` had 60 of some 70 in each of its two functions, and
`ship-3d-rt` 54 that compile, of 134.

## The tool itself

- CI checks the CLI on Rust 1.88 and runs the unit and integration tests and the selftest
  on stable Rust. The preview tests cover twelve example ports and require every step
  that can run without Rattle to pass.
- `stress`, on all example ports but the two with `std::simd`: no difference between the compilers, on over 150,000 inputs,
  and no stack that grows. It does find a mistake in Rattle's compiler that its threat model lists, and the size that
  kills [a proved port that calls itself](../examples/README.md#proved-and-it-still-dies).
- The warnings about what Rattle lacks, on parts of the standard libraries of Python and Go and on published packages. They
  read the text, so they can miss something, or be wrong about a name.
- `prove`, with Rattle, on `grep`'s proofs and with a script in the place of an AI. A real AI, Claude Code, was
  [measured on 16 small ports](../bench/prove#results), once each. It proved 14, and said of the other two that they are
  false, which is so. The [local CPU pilot](../bench/prove#local-cpu-pilot) tried two Qwen2.5-Coder models on four new
  tasks. With one attempt per task, neither model proved any of the four.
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

## Rattle's compiler, without proofs

- `run` and `build`, with the installed compiler: 19 small programs, which also check what
  `explain writing` says Rattle has and lacks. The `Proofs` workflow repeats them.
- With the stage-1 compiler of the bootstrap, the `unproved` runner builds and runs the shipped example (120 of 120
  cases, the gate's behavior steps, mutation testing), and generated ports and harnesses from all six languages: Rust
  structs, enums and methods; Python and TypeScript structs and enums; Go strings, `Result`, `char`, tuples and slices;
  C structs behind pointers; and the `wc` program with its shell. Each harness compiled as generated, and every
  hand-written port matched.

## What hasn't, yet

**Larger proofs.** Forty-two functions have been proved end to end at L3: the 15 of Go's `unicode/utf8`, the three of an
image format, three that make up the Game of Life, a fast version of it, two that pack and unpack recordings of it, three
that keep a world as its seed and changes, four famous for their bugs, one that keeps leaves apart, one over strings, and three that
work for any type, among others. So have two whole programs, a small `wc` and a small `grep -F`. One library has been
proved whole, `unicode/utf8`, and it is a small one. No program longer than about two hundred lines has been.

## Known limits

Whole programs have [limits](whole-programs.md#limits) of their own, and [some types](languages.md#types-that-work) need
a wrapper.
