# Changelog

## Unreleased

- The README starts with `analyze`, which ranks the functions of your own code, and shows how an AI can rewrite a proved port without
  anybody having to read the new code.

## 0.19.2 (2027-01-01)

- The README is short, and starts with a first port to try. Everything else is in pages of its own, listed in `docs/README.md`,
  which a release's archives now have too.
- A new example, `leaves-rt`: a check that two leaves of a tree never touch, at any moment and in any wind of a formula.
- Contracts that need a universe level, such as those about real numbers, work in the preview and in the `strength` step. Before,
  `fn f<level l>(..) where l >= 1, logic l` stopped both.
- `lint` no longer warns (RA009) about the fields of a `record` in `specs/`.
- The README says that Rattle itself isn't maintained, as Rattle's own README does.

## 0.19.1 (2026-12-29)

- `roundtrip` and `equivalent` could say "proved on u8" of a port with a type of its own called `u8`, such as `type u8 = bool`, after a
  proof about that type. The theorem is now in a module of its own, `ra_relation`, where such names mean Rust's, and the port is refused. The
  gate wasn't affected. A proof written by hand for the theorem now starts with `ra_relation-`, as the build prints it.
- `curl -fsSL https://raw.githubusercontent.com/spenservalerga/Rattle-Anything/main/install.sh | sh` works again without the GitHub CLI. It
  checks the SHA-256, and the build provenance too if the GitHub CLI is there and signed in, and says which it did.
  `RATTLE_ANYTHING_REQUIRE_PROVENANCE=1` refuses to install without the second.
- `setup` says that the MCP server has only the docs, `setup --trusted` turns on every tool, and running `setup` again no longer takes that back.
- `bridge`, `contract review`, `contract lock` and `trust` name the local files that the original uses and the lock doesn't cover, such as an
  imported helper or an included header. `contract track` covers them, as before.

## 0.19.0 (2026-12-28)

- Add model equivalence proofs and optional comparisons of two source-language originals and their ports. Ship reusable total primitives with `proof-library`.

## 0.18.0 (2026-12-28)

- Add `roundtrip` to check a total composition in an isolated Rattle package. Preview the generated theorem with `--show` and inspect the input digest in JSON.

## 0.17.0 (2026-12-28)

- Follow direct calls across source modules during mutation testing. Focus on a single file with `--file` and inspect per-file mutation results in JSON.

## 0.16.0 (2026-12-28)

- Add `verify-project` with a plan preview, explicit execution, per-port minimum levels, test-only results, declared gaps and JSON output. Strict runs require every listed component to pass its signed Rattle gate.

## 0.15.0 (2026-12-28)

- Add single-workspace cache mode, resource diagnostics with CI exit status, and a dry-run shared cache cleanup command.
- Stream Bazel progress to stderr on request. Explain disk and memory failures while keeping the original diagnostics and proof requirements.
- Disable VCS stamping in temporary Go harness builds so incomplete Git metadata cannot block verification.

## 0.14.1 (2026-12-28)

- Report L0 memory safety separately from behavior comparisons and optional contract locks. Expose the lock state in JSON and JUnit, including on failed gates. Proof and signature requirements are unchanged.

## 0.14.0 (2026-12-28)

- Require a signed, matching contract and Rattle in strict mode. Optionally sign canonical evidence files and verify their history against an independent digest.
- Upgrade SHA-2 and pinned GitHub Actions. Existing file checksums and evidence use the same lowercase hexadecimal format.

### Upgrading from 0.11.0

- MCP now serves documentation by default. Only enable `mcp --trusted` for trusted clients and projects. Linux users can run verification in a disposable sandbox without network access.
- The installer requires GitHub CLI and signed build provenance. Release assets include a CycloneDX dependency inventory for each platform.
- Daily upstream compatibility checks propose reviewed compiler updates. Installed toolchains stay pinned.

## 0.13.0 (2026-12-27)

- Run CLI commands and local proof writers in an opt-in Linux sandbox with isolated networking, a clean environment and resource limits.
- MCP serves embedded documentation by default. Start with `mcp --trusted` only for projects and clients you trust.

## 0.12.1 (2026-12-27)

- Pin workflow actions, check RustSec advisories and licenses, and scan source and workflows with CodeQL.
- Attach dependency inventories and signed GitHub build provenance to releases. The installer requires GitHub CLI attestation verification before extraction.
- Check Rattle upstream daily. Compare independent compiler builds and test
  candidate revisions on disposable runners before proposing a reviewed lock
  update. Existing CLI installations keep their pinned compiler.

## 0.11.0 (2026-12-27)

### Added

- `contract track DIR --auto` includes local source files and manifests in contract
  review, locks and signatures. Use `--include FILE` for additional inputs. Review
  shows added, changed and removed files. Changes invalidate saved evidence.
- `maintain DIR --output NEW_DIR` replays recorded inputs against the current
  original and a preview of the port. It stages proposed recordings and a JSON
  report for review, leaving the existing recordings and lock untouched.
- `gate DIR --junit FILE` writes a JUnit XML report for CI, including setup errors.
  It works alongside JSON output and preserves the gate's exit status.

### Benchmarks

- The [Go path benchmark](https://github.com/spenservalerga/Rattle-Anything/tree/v0.11.0/bench/path)
  covers all eight exported functions in Go 1.22.12. Rattle checked termination and
  panic safety. The port matched Go on 1,018 recorded and 800 held-out inputs.
  These comparisons sample behavior. The benchmark leaves the contract unlocked.
- The [proof benchmark](https://github.com/spenservalerga/Rattle-Anything/tree/v0.11.0/bench/prove)
  now has 20 tasks and can compare multiple writers. In an offline pilot, two
  Qwen2.5-Coder models each attempted the four new tasks once. Neither proved any.

### Upgrading

Rerun checks after upgrading. Saved results are tied to the CLI version.
Existing locks keep their original scope. To include dependencies, run
`contract track`, review the selection and approve the updated contract yourself.
Run the full gate again after approval.

## 0.10.1 (2026-12-27)

### Fixed

- `status` and `trust` detect changed and deleted files by content. Run checks again to
  refresh reports from earlier versions. Existing contract locks still work.
- `trust` reports actual gate comparisons for each unit, including mismatches, skipped
  inputs and exclusions.
- The gate tries each held-out input once. It fills spare slots from small finite
  domains, including every remaining byte when the budget allows.
- Building the CLI requires Rust 1.88. CI checks the minimum version.

## 0.10.0 (2026-12-25)

A port made with 0.9.0 keeps its contract and its lock. Run `rattle-anything bridge --refresh DIR` on it once, since the
generated files have changed.

### Added

- **A ship that nobody can crash, proved.** `examples/ports/ship-rt` stands between a pilot and a ship, and Rattle checked
  that the ship never touches rock, whatever the cave and whatever the pilot does. In `examples/ship` a thousand
  pilots try.
- **The same in 3D, proved.** `examples/ports/ship-3d-rt` does that for caves and ships with three directions, and
  `examples/ship-3d` flies a swarm of them through a tunnel.
- **A lock that only you can make.** `contract sign` signs a locked contract with your SSH key, which can be in a device
  that asks for a touch. With `--signers FILE` or `RATTLE_ANYTHING_SIGNERS`, the gate refuses a lock that none of your
  keys signed. Until now anyone who could edit a port, an agent included, could lock it again.
- **`rattle-anything trust DIR`**, one page on what a port's proofs rest on: what Rattle proved, what only tests show, what
  a person agreed to, and what is taken on trust. It is an MCP tool too.
- **Whole programs, proved.** From L1 up, the shell around a program's port has a contract and a proof of its own, so
  Rattle checks the program from the bytes that it reads to those that it prints. `examples/ports/wc-rt` is the first.
- `bridge --program --bytes` for programs of raw bytes, and `--errors` for what they print on stderr.
- **Programs that read files, proved.** `bridge --files` is for programs whose arguments name files. The port says which
  ones it reads, and Rattle checks that the program reads just those, whole and in order. `examples/ports/grep-rt` is a
  small `grep -F`.
- **`rattle-anything prove DIR --with "COMMAND"`** has an AI write the proofs. It gets the open goals round after round until
  the whole gate passes, and it can change nothing but `proofs/`: the contract goes back to what it was if it is touched.
  `bench/prove` has 16 small ports to measure an AI on. Claude Code proved 14, and found that the other two claims are false. It is an MCP tool too, without the command.
- **Generic functions.** Their ports are generic too, so one proof covers every type with the bounds, while the cases try one
  type, `u8` or what `--types "type T = .."` says. From Rust, Go, Python (`TypeVar`, `def f[T]`) and TypeScript (`<T>`).
- **Trait objects.** A function that takes `&dyn Shape` or `Box<dyn Shape>`, or a base class or interface in Python and
  TypeScript, gets a port that is generic over the trait, with an enum of the original's types for lists that mix
  them. The original still runs with its own objects. `examples/ports/any-type-rt` has both, proved.
- **A whole library, proved.** `examples/ports/utf8-rt` now has all 15 functions of Go's `unicode/utf8`, against one spec that
  says what UTF-8 is. Rattle also checked the spec: decoding undoes encoding, and `Valid` is true for UTF-8 as Rattle's
  own library defines it, and for nothing else.
- **An image format, proved.** `examples/ports/qoi-rt` is a port of the C reference code of QOI, the "Quite OK Image"
  format. Rattle checked that every picture comes back exactly, whatever is in it, and that no file, however damaged, makes
  the reader crash or hang. `examples/qoi` converts pictures with it.
- **A search for the inputs that matter.** `record` and `bugs` watch which lines of the original run, in all five languages,
  and grow new inputs from those that get further, with words and numbers from the source. Both say which lines no input
  reached. On Go's `html.UnescapeString`, 200 recorded inputs reached 20 of 78 lines before, and 74 now.
  `record --no-search` leaves it out.
- **`rattle-anything stress DIR`**, for two things that no proof covers. It measures the port's stack and finds the size of
  argument that kills it: a port in `examples/stress` is proved right and dies with 260,000 items. And it gives thousands of
  inputs to both Rattle's build of the port and rustc's, which finds a mistake in Rattle's compiler that its threat
  model lists. It is an MCP tool too, and `trust` says what it last found.
- **A warning before you start.** `analyze` and `bridge` list what a function uses that Rattle lacks, by itself or through
  the functions of its file that it calls, in all five languages: packages, regular expressions, JSON, `async`,
  goroutines, dates, random numbers and more, each with its line and what to do instead.
- **`bugs --against FILE[:FUNCTION]`** runs a second implementation on every input too, and lists where the two differ.
- C functions that return a list and give its length through a last parameter, `size_t *len`: `Option<Vec<T>>` in the port.
- A Go `string` can be `&[u8]` in the port, and `Vec<u8>` as a result, since it can hold bytes that aren't UTF-8.
- Lists of bytes are often text in the generated inputs, whole or damaged. Random bytes hardly ever had a character
  of more than one byte in them.

### Changed

- **Faster checks.** The gate remembers which questions about a contract's `strength` Rattle couldn't answer, so it asks
  them once per contract instead of on every run: 13 seconds become 2 for `examples/ports/qoi-rt`, and 16
  become 5 after an edit. `mutate --proofs` asks for Rattle's quick look first, which can refuse a planted bug in 2 or 3
  seconds where a build takes 20, as it does for `utf8-rt`. The gate still builds the whole proof, and so does `mutate` before it says that a bug still proves.
- `analyze FILE` ranks one file's functions. It used to find none.
- `contract review` lists what a trait's ghost members mean for each type.
- `contract review` shows a program's recorded runs as commands and text, not as lists of bytes.
- A program's shell is in `shell/NAME/` instead of `shell/src/NAME.rs`. `bridge --refresh DIR` moves it.
- The gate says once what is the same for five functions or more, and not on a line for each.
- The gate said "unchanged since the user locked it", which it can't know. Now it says whether the lock is signed.

## 0.9.0 (2026-12-24)

### Added

- **A QR code maker, proved.** `examples/ports/qr-rt` makes QR codes from any text up to 271 bytes, and Rattle
  checked that whoever reads one gets the text back, that it is the smallest that fits, that what a camera looks
  for is in its place, and that the check bytes add up. `examples/qr` draws one in the terminal.
- **A reader for damaged QR codes, proved.** `mend` in the same port gives the text back as long as in each block no
  more than half as many bytes are wrong as it has check bytes, and never makes one up. `examples/qr --hole` tears a
  hole in a code that it can still read.
- **`rattle-anything improve DIR`**, for code that an AI rewrites again and again. It keeps a rewrite of a proved port
  only if the whole gate passes, against the same locked contract, and it is faster. If not, the last proved version
  comes back. `--with CMD --rounds N` has a command write each version. It is an MCP tool too.
- **A prime counter that got 2 million times as fast**, in four proved versions: `examples/ports/primes-rt`, with every try
  that was kept or refused. One of the refused passes every test.

### Changed

- The gate and `diff` no longer wait 10 seconds for a port on each input where the original has no answer: above L0
  there is nothing to compare, so it gets a second.

### Fixed

- The downloads have the licenses of the libraries in them, in `notices/`, which they lacked.
- The lint said that a name isn't defined in `specs/` when a spec passes it on from another module with
  `pub from M use name`.

## 0.8.0 (2026-12-24)

### Added

- **`rattle-anything bugs DIR`** says where the original itself goes wrong, since a faithful port copies that too:
  crashes, endless loops, answers that don't fit the port's type or aren't the same twice, and arguments that it
  changes. In C it also sees numbers that wrap around, reads and writes outside an array and other undefined
  behavior, and in Go numbers that wrap around. Each comes with its line and the smallest input found, and you
  decide what the port does there. It finds what its inputs reach, so finding nothing isn't a proof. It is an
  MCP tool too.
- **`contract review` shows where the original goes wrong** on the recorded inputs, and whether the port's contract
  takes them.

## 0.7.0 (2026-12-23)

### Added

- **`rattle-anything goals DIR`** lists what Rattle can't prove yet in a port, in seconds and without the build's
  output. `--function NAME` shows one function's goals whole, with the facts they may use and how to answer them.
  It is an MCP tool too. It isn't a verdict: that is still the gate's build.
- **`contract review`** is a contract as a person can read it before they lock it, on a phone if need be: plain
  words for each clause, what the original answered to a few inputs, and wrong answers that the contract would
  still accept. Whoever writes the contract writes the words, above each clause, and the review says where they are
  missing. It is an MCP tool too, called `review`. Locking still isn't.
- **The gate says how strong the contract is.** Its new `strength` step says that the contract allows only one
  answer, or shows one that the original doesn't give and that Rattle proved the contract accepts. That is a
  `NOTE`, not a failure, since it can be what you meant.
- **A museum of famous bugs.** `examples/ports/museum-rt` has binary search, a heartbeat's answer, a date and a
  signature check, proved. `examples/museum/bugs` has Java's overflow, Heartbleed, the Zune's endless loop and
  Apple's `goto fail` as small diffs, and Rattle refuses each of them.
- **A world in 13 bytes, proved.** `examples/ports/world-rt` keeps a landscape as the seed it grew from and what
  somebody built on it: 4.2 MB to 5,297 bytes with a castle on it, where `xz -9` gets 804 KB. Its proof says
  that every world comes back exactly, that an untouched one takes at most 78 bytes however large it is, and
  that any bytes are safe to unpack. `examples/world/main.rs` grows one, builds in it and packs it.
- The `Proofs` workflow checks both new ports, and that the bugs planted in them are refused.

### Fixed

- **`mutate` took any failed build for a refusal.** On a full disk it said that a planted bug was "refused by the
  proof" or "doesn't compile". A refusal now needs an error in the source. Other bugs are marked `UNTESTED`, with
  what stopped the build, and `mutate` doesn't pass.
- **`mutate` could take a weak contract for a complete one.** It read `ensures { result ≡ 0 → .. }`, which says what
  follows if the answer is 0, as saying what the answer is. A planted bug that still proved was then marked `same`
  and not `SURVIVED`.

## 0.6.0 (2026-12-23)

### Added

- **Conway's Game of Life, proved and animated.** `examples/ports/life-rt` ports three Python functions,
  up to a whole board's next generation, at L3. `examples/life/main.rs` draws it in the terminal from the
  very file that was proved.
- [An examples page](examples/README.md) with pictures, each marked proved or not, and a clip at the top
  of the README: a bug that passes every test, refused by its proof.
- **The Game of Life at full speed, proved.** `examples/ports/life-fast-rt` does 256 cells at a time with
  vector instructions, and its proof says that it gives the same boards as the plain rules.
  `examples/life/race.rs` races it against the plain port on 16 million cells.
- **A compressor that knows the rules, proved.** `examples/ports/life-video-rt` packs recordings of the Game
  of Life by storing only what the rules don't predict: 13.1 MB to 23 KB, where `xz -9` gets 932 KB. Its proof
  says that every video comes back exactly, how large one can get at worst, and that any bytes are safe to
  unpack. `examples/life/video.rs` records one and packs it.
- **A path-traced rattlesnake**, `examples/snake/main.rs`: a new program in one file of plain Rattle, with
  nothing proved.
- The `Proofs` workflow checks the three new ports, and that a bug planted in each is refused.

### Changed

- `mutate` also plants bugs in the functions of `src/lib.rt` that a unit calls, and says which one each is in.
  A unit that left its work to others had none planted, and `mutate` passed. It says so now if there was
  nothing to change.
- `mutate` reports each bug as it goes, stops at the first case where one crashes or hangs, and gives it 4 GB
  of memory at most.

### Fixed

- `lint` and the gate said that a spec wasn't defined when it was `unfoldable pub` or came from
  `pub use MODULE as name`, and took `specs.words.at` for the parameter `words`.

## 0.5.0 (2026-12-23)

From watching a new program, not a port, being written in Rattle with this tool.

### Added

- **`rattle-anything run FILE` and `build FILE`** build a program written from scratch with Rattle's
  compiler, without Bazel, and run or keep it. They check no proof, say so, and have no part in the
  gate. Before, the compiler's command had to be worked out by hand, with its seven libraries.
- **`rattle-anything toolchain path`** prints Rattle's folder, for scripts.
- **`rattle-anything explain writing`**, for writing Rattle without an original: what its Rust dialect
  lacks and what to use instead, which vector casts are slow, and how to prove parts of a program.
  Rattle checks what it says, in the `Proofs` workflow.
- `doctor` says when `build` and `run` are ready.

### Changed

- The README and the skill say up front that Rattle makes programs only for x86-64 Linux.

## 0.4.1 (2026-12-22)

**Record again** (`rattle-anything record`) any port whose original's file holds many constants, such
as a table: the first fix below makes its cases stronger.

### Fixed

- **A wrong port could pass every behavior check.** Constants from a file with a table, such as a
  CRC's, used up the inputs before the later parameters had their turn, so `diff` and the gate could
  pass a port that ignored one. Each parameter now gets its share. An L3 proof with a full contract
  refused such a port already.

From porting functions of published libraries, as a newcomer would. Of 20 files with
something to port, 7 could be recorded whole before, and 18 can now.

- **An original can be one file of a package.** A Python file with relative imports, a Go file that
  uses its package's other files, and a Rust file that uses its crate's modules or dependencies
  couldn't be recorded. Each now runs as part of its package, whose own files stay as they were.
- **Python's keyword-only parameters** were passed by position, so every call failed.
- **JavaScript and TypeScript functions that aren't exported** can be recorded.
- **More signatures are read**: Go results that share a type (`(q, r uint64)`), Python `bytes` and
  type aliases, TypeScript aliases and number unions, and C types behind typedefs and macros.
- **A `pub(crate)` or `pub(super)` Rust function** was copied to the port as `pub(crate) pub fn`,
  which doesn't compile.
- **Rattle under `/tmp`**: a proof could fail because Bazel hides `/tmp` from its steps. Run `bridge
  --refresh` on a port made before.
- **`analyze` took a Python function whose signature spans lines for a one-line function**, and
  recommended it first. It also skips minified files.
- **`TASK.md` named a skill of Rattle's by a path that doesn't exist.**

### Changed

- `record` says when an original doesn't return on some input, and waits less for later ones.
  zlib's `x2nmodp` loops forever on a negative length.
- `record` warns when nearly every answer is the same: the inputs don't reach what the original does.
- A Python original whose imports are missing gives a message in place of a traceback.

## 0.4.0 (2026-12-22)

### Added

- **`setup` connects your coding agents.** It adds the MCP server and the skill to Claude Code,
  Codex, Cursor, Gemini CLI and OpenCode, whichever it finds, and `setup --remove` takes them
  out. It changes only its own entry, keeps a copy of each settings file, and leaves a file it
  can't read alone. `--dry-run` shows what would change.
- **`toolchain install` gets Rattle without the bootstrap.** It installs Rattle's source and a
  compiler already built from it, in place of building one for 4-6 hours. It accepts only the
  commit and the compiler, by SHA-256, that this release names. The other commands then find Rattle
  without `RATTLE_HOME`, which still comes first. `toolchain status` checks the installed files.

### Changed

- JSON files that the CLI rewrites keep the order of their keys.

## 0.3.0 (2026-12-22)

### Fixed

More ways that a wrong port could pass the gate:

- **The contract lock didn't cover the original.** A port could be compared with another
  function, file or command than the one the user reviewed. The lock now covers them, and
  `contract show` prints them.
- **Edits to the lock itself**, such as a higher count of accepted inputs, went unnoticed.
- **An edited recording passed.** The gate now asks the original for each recorded answer again.

### Changed

- **L1 and L2 need a contract lock too.** Before, only L3 did.
- **Locks from 0.2.1 and earlier need the user's review again**, since they don't say what the
  port is compared with. Run `contract show`, then `contract lock`.
- The docs say that a proved port is a library, and that Rattle runs some checks only on a
  whole program.

## 0.2.1 (2026-12-22)

### Fixed

Ways that a wrong or weaker port could pass the gate:

- **Skipped proofs.** Lint looked for `proved = False`, so `proved = not True` passed. The gate
  now takes only the build files and harness that the tool generates. If it refuses yours, run
  `bridge --refresh DIR`.
- **A `requires` that leaves out inputs the original answers.** Even `requires { x < x }`
  passed. A new `requires` step has Rattle prove that each such recorded input is allowed. The
  user can accept some with `contract lock --accept-refused N`.
- **Changes that the contract lock missed:** constants and types that the contract names,
  `lemmas/`, and any clause after a `spec`, a `where` or a starred clause such as `requires*`.
  A lock on a contract that names such an item, or on a port with `lemmas/`, needs the user's
  review again.
- **Inputs where the original timed out** weren't reported. They now count with those where it
  fails (`--accept-excluded`), and held-out inputs that mostly time out fail.

Also:

- **`mutate` works in a copy**, so stopping it no longer leaves a planted bug in the port. A
  mutant that doesn't compile is marked `invalid`, not `killed`.
- **The port is no longer called outside its `requires`** where the original fails. A proved
  port has no check left there, so it could crash, and a correct port couldn't pass.

### Changed

- **Installs as `rattle-anything-cli`** from crates.io: `cargo install rattle-anything-cli`.
  The command is still `rattle-anything`. A crate named `rattle-anything` on crates.io is
  another project.

### Added

- **An install script** for the prebuilt binaries, for x86-64 Linux and macOS without Rust:
  `curl -fsSL https://raw.githubusercontent.com/spenservalerga/Rattle-Anything/main/install.sh | sh`.
  It checks each download's SHA-256.
- **Publishing to crates.io** from the release workflow, once the repository has a
  `CARGO_REGISTRY_TOKEN` secret. Without one it skips that step.

## 0.2.0 (2026-12-20)

### Added

- **More types without a wrapper:** `char`, `[T; N]`, tuples, `Result<T, E>`, plain structs
  and `&T` of any of them. `&mut` parameters are compared by their value after the call.
  Structs are read from Rust structs, Python dataclasses and named tuples, and TypeScript
  interfaces, or given with `--types`.
- **Several functions per crate:** `bridge FILE FN --into DIR` adds a unit to an existing
  crate. `record`, `diff` and `mutate` take `--unit`; the gate and the contract lock cover
  every unit.
- **Whole programs:** `bridge FILE --program` records stdin and arguments against stdout
  and exit status, for Python, Node, a Rust file, or any command (`--program-cmd`). The port
  is a function, and a generated shell does the reading and printing; the gate also replays
  the recording through the built program.
- **C and Go originals** with built-in harnesses (`explain c`, `explain go`).
- **Enums:** unit, tuple and struct variants, in the wire format (`v<index>{fields}`) and in
  signatures. They are read from Rust enums, Python `Enum` classes, and TypeScript `enum`s
  and string-literal unions, or given with `--types "enum Dir { Up, Down }"`. When the
  recording already holds every input the signature allows, the gate's held-out step says
  so instead of failing for want of new inputs.
- **Methods:** `bridge FILE Type.method` for Python classes, TypeScript classes and Rust
  `impl` blocks. The port is a free function `type_method` whose first parameter is the
  receiver, `&mut` if the method changes it. A Rust method's body is copied with `self`
  renamed. The Rust original's harness is now a child module of the original, so private
  items work as they are.
- **A whole file at once:** `bridge FILE --all` bridges every top-level function whose
  signature can be inferred, methods included, as units of one crate, and lists the others
  with the reason.
- **Go structs, pointers and methods:** a Go original's structs (unexported fields and tags
  included) are read from the file, a `*P` parameter is `&mut P`, and `Type.Method` bridges
  a method with its receiver as the first parameter. A slice parameter whose elements the
  body changes is inferred `&mut [T]`. `bridge FILE.go --all` skips `go test` functions.
- **C structs:** a C original's structs (`struct NAME {..}` and typedefs, nested ones
  included) pass by value as `&P`, through a `const` pointer as `&P`, and through any other
  pointer as `&mut P`, compared after the call. A struct can be returned by value.
- **A second shipped example, `examples/ports/utf8-rt`:** four functions of Go's
  `unicode/utf8` at L3, whose gate passes with Rattle's toolchain. The original is Go
  1.24.7's `utf8.go`, under Go's BSD license (`examples/originals/LICENSE-go`).
- **Guides:** `docs/verify-with-rattle.md` sets up Rattle's toolchain and runs the shipped
  examples through it; `explain proofs` (`skills/rattle-anything/proofs.md`) collects the
  patterns that answered their goals: invariants, rule sets for the default tactic, bit laws,
  lemma chains through `omega`, and checked casts.
- Python and TypeScript list and struct parameters that the body changes (`append`, `push`,
  `sort`, element and field assignment, `del`) are inferred `&mut`, so the value after the
  call is recorded and compared.
- `record --args "ARGS"` adds an argument list to a whole program and records with it. When
  the original's source names a flag (a string literal like `"-l"`) that no list uses,
  `record` and `mutate` name it and the command that adds it, but leave the choice to the
  user: recording runs the original. The MCP `record` tool takes `args`.
- Generated inputs include the integers the original's source names (`0xD800`, `1 << 7`,
  `'\U0010FFFF'`), each with its neighbours, for integer and `char` parameters. Recording Go's
  `utf8.ValidRune` without them never reached a surrogate in 200 cases.
- Bridging a Go function with a `rune` parameter says that `char` leaves out negative values,
  surrogates and values past `0x10FFFF`, and how to keep them (`--sig` with `i32`).
- `mutate --proofs` marks a mutant `same`, not a survivor, when it still proves a contract
  that fixes the result (`ensures { result ≡ .. }` on a `#[total]` function with no `&mut`
  parameter): it computes the same function. Go's `AppendRune` has one, a guard that an
  earlier branch makes redundant.
- Lint rule RA021: a clause names `specs.NAME`, but nothing in `specs/` defines it.
- The MCP `bridge` tool takes `types`, `into`, `all`, `program`, `program_cmd` and `args`;
  `record`, `diff` and `mutate` take `unit`.
- `doctor` checks for `cc` and `go`; `analyze` ranks C functions.
- A release workflow that attaches binaries to a GitHub release when a `v*` tag is pushed, or
  when a release is published on GitHub, which creates its tag.

### Changed

- A crate's Bazel module is named after its first unit, so adding a unit doesn't rename it.
- A port's generated `.gitignore` leaves out `.bazelrc` and `MODULE.bazel.lock`, which hold
  this machine's paths; `bridge --refresh` writes them.

- `contract lock` refuses while a clause names a spec that nobody wrote.
- Generated specs put every `from` line above the first declaration, as AnTT requires, and
  import `ltb_ℤ`, `leb_ℤ`, `eqb_ℤ`, `◌/ℤ◌` and `◌%ℤ◌` from `RattleIntegers.Integer` when a
  signature has signed integers. Both came from checking generated specs with Rattle's AnTT.
- The Node harness reports integers past 2^53 as out of range: the original's value may
  already be rounded.
- Strings in diffs render with Rust escapes.
- `bridge --all --into DIR` says to use `--out` when DIR isn't a project yet.
- **The `unproved` runner:** `--runner unproved` builds the port and harness with Rattle's
  compiler step by step, as Rattle's bootstrap does, and links them with `--unproved`, without
  Bazel. The standard library is compiled from `RATTLE_HOME` once per compiler, into the user's
  cache. The stage-1 bootstrap compiler works. It runs Rattle's dialect and semantics but
  checks no proof, so the gate never passes on it. Checked with Rattle's stage-1 compiler on
  the shipped example and on generated ports from all six languages: strings, `char`,
  `Result`, tuples, slices, structs behind pointers, enums and a whole program.
- `bridge FILE --all` takes one `--sig` for each function whose types can't be inferred (the
  MCP tool takes `sigs`), and refuses a `--sig` that names none of the file's functions.
- `status [DIR]` (and the MCP `status` tool): each unit's recording and port, the last diff
  and gate, the contract lock, and the next step.
- Rust type aliases without parameters are spelled out in signatures and in the port's copy
  of the body.
- A port's `.bazelrc` sets a Bazel disk cache shared by every port
  (`~/.cache/rattle-anything/bazel`), so Rattle's standard library is proved once rather than
  in each port's first build.
- First runs with Rattle's own toolchain: `gate --runner rattle` passes on the shipped example
  (harness through Bazel, proof checked by `bazel build //:port`), and a planted wrong port
  fails its proof. Two generated L3 projects, a Python `clamp` and a Rust counting loop, pass
  it too.
- A spec's header imports the variants of the port's enums along with the enums, as a spec
  that matches on them needs (a name two enums share, or the prelude's, is left out).
- `mutate` also swaps methods of the same type: `min` and `max`, and the add and sub of
  `saturating_`, `wrapping_` and `checked_`. A port of `c.limit.saturating_sub(c.count)` had
  no mutant at all before.
- The invariants template shows what proved there: the spec imported under another name (the
  invariant record has the function's), and a `for` loop's invariant that bounds its counter.
- The consts a Rust port's copied body uses come with it: the file's top-level ones, and a
  method's associated ones as top-level consts (`Self::MAX` is `STACK_MAX`). Found by building
  `stack.rs`'s port with Rattle's compiler.
- Found by bridging real code (Go's `unicode/utf8` and the `strsim` crate): the analyzer
  panicked on a method's parameters in a Rust `impl`, and a multi-line `#![allow(..)]` broke
  the Rust original's harness. Both are fixed.
- The end-to-end tests now find `go` (it takes `go version`, not `--version`), so their Go
  half runs.

## 0.1.0

First release: `analyze`, `bridge`, `record`, `diff`, `lint`, `contract`, `mutate`, `gate`,
`level`, `doctor`, `explain`, `selftest` and an MCP server, for Python, TypeScript/JavaScript
and Rust functions, with the `rattle`, `preview` and `cmd:` runners and an agent skill.
