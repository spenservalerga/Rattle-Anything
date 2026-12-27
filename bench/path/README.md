# Porting Go's path package

The port implements all eight exported functions from Go 1.22.12's
[`path.go`](https://github.com/golang/go/blob/go1.22.12/src/path/path.go) and
[`match.go`](https://github.com/golang/go/blob/go1.22.12/src/path/match.go).
The reference is the installed Go standard library, called through
[`original/path.go`](original/path.go). The runner checks both upstream source
hashes before making a port. Only use a trusted Go installation.

| Go | Rattle | Representation |
| --- | --- | --- |
| IsAbs, Base, Clean, Dir, Ext | is_abs, base, clean, dir, ext | Byte slices preserve invalid UTF-8 and embedded zero bytes. |
| Split | split | Two byte vectors hold the directory and the file. |
| Join | join | A slice of byte vectors represents the variadic arguments. |
| Match | match_path | Two booleans mean matched and bad pattern. Go defines just one possible error. |

The Rattle code accumulates names on a stack to resolve parent components.
It keeps leading parent references separately so another parent cannot cancel them.
The matcher checks character classes and syntax even after a mismatch. A question
mark consumes one rune. A star can skip one byte at a time up to a slash.

## Reproduce

Use Go 1.22.12 and Python 3 on x86-64 Linux with
[Rattle's toolchain and Bazel](../../docs/verify-with-rattle.md). From the repository root,
choose a new work directory outside the checkout.

```sh
cargo build --release --locked
target/release/rattle-anything toolchain install
python3 bench/path/run.py --work /tmp/rattle-path
```

For a behavior-only run with rustc, add `--preview`. The runner records 100 generated
inputs per function plus the paths, path lists and patterns in `corpus.py`. It then asks
the gate for 100 distinct held-out inputs per function. It fails on missing comparisons,
mismatches, skipped inputs or exclusions. See the work directory for the complete
gate JSON, Go coverage profile, generated port and measurements. A warm Bazel cache
can save the time of proving the standard library.

## What the result means

The target is L2. Rattle checks termination and panic safety for every function.
The port also specifies exactly when a path is absolute and that Base, Clean and
Dir always return nonempty byte strings. Equivalence to Go for all eight operations
is tested on examples. These properties alone cannot establish full equivalence.

**This is an unlocked benchmark.** The runner never grants human approval. A
successful Rattle measurement requires the real gate to pass every step except
`contract` and record `passed: false`. A preview must also fail the proofs step.
The generated port stays available for a person to inspect with `contract review`.
After approval, run the gate independently for a release decision.

## Coverage and maintenance

The fixed corpus includes repeated separators, leading and nested parents, empty
lists, malformed patterns, escapes, Unicode and invalid bytes. Replaying the
1,018 recorded cases under Go's coverage instrumentation reached 74/74 statements
in path.go and 107/108 in match.go. The remaining statement returns a pattern
error while retrying a previously parsed chunk at a new position in the name.
Held-out comparisons are separate from the coverage measurement.

The runner scaffolds the crate, installs the hand-written port and specification,
records the cases and measures coverage and gate time without manual edits.
For an upstream change, review the two Go files before updating either digest,
run both versions in separate folders and compare their per-unit recordings.
Check the byte adapters again if a signature or error type changes. Review new
outcomes and update the port and corpus as needed. Changing the expected digest
alone cannot establish compatibility.
