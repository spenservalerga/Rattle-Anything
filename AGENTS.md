# Working on Rattle Anything

A Rust CLI (`src/`), an agent skill (`skills/rattle-anything/`), and examples. Rattle itself is
not in this repository: see https://github.com/anthropics/rattle, whose `skills/rattle` and
`skills/antt` describe the proof language.

- `cargo test` runs unit tests and `tests/cli.rs`, which drives the binary end to end and
  skips steps whose tools (python3, node, rustc) are missing. `cargo run -- selftest` checks
  that the checks catch planted wrong ports.
- Before a commit: `cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `cargo test`.
- `tests/proofs.sh` has Rattle check the proofs of the examples and refuse a planted bug in each, in the `Proofs`
  workflow. It runs for changes to `src/`, `examples/` and the like, and weekly. The workflow has four machines share
  the ports, `tests/proofs.sh BINARY 1/4` and so on, and keeps the proved standard library between runs, but proves it
  again each week. Locally all of it takes about 12 minutes and 16 GB of disk the first time.
- `toolchain/build.sh` builds Rattle's compiler from source in parts, for the `Rattle toolchain`
  workflow, which is started by hand. To move to another version of Rattle, change both lines of
  `toolchain/rattle.lock`, with a hash from a build on another machine.
- `skills/rattle-anything/languages/*.md`, `proofs.md` and `writing.md` are embedded by `explain`,
  so keep them accurate. `tests/writing.sh` has Rattle check what `writing.md` says, in seconds.
- `tests/stress.sh` checks `stress` with Rattle, in under a minute once its library is proved. `src/lacks.rs` has the table
  of what Rattle lacks: check a new row with its compiler, and Rust's in `tests/writing.sh`.
- `README.md` is for newcomers and stays short. Details go in `docs/`, whose `README.md` lists every page. `tests/docs.rs`
  checks the links, that `docs/commands.md` has every command, and that the README's first port gives the output it shows.
  A new version is also named in `docs/status.md`, `docs/install.md` and `install.sh`.
- `examples/media/make.py` makes the pictures in the READMEs from real runs. Run it again when the
  gate's output or an example changes.
- `notices/collect.sh` puts the licenses of the libraries in a release's archives. CI runs it too.
- Generated Rattle code (`harness::rust`, `scaffold.rs`) must stay within what Rattle's
  standard library and Rust dialect support. Prefer index loops and `push_str` to iterator
  chains and less common methods.
- Never add a way for the gate to pass without Rattle checking the proofs, or a tool that
  locks a contract on the user's behalf.
