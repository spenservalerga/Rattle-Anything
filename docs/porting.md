# Port a function

[All docs](README.md)

A port picks a level, follows one loop of commands, and is done when the gate passes. For a command-line tool, see
[whole programs](whole-programs.md).

## Pick a level

A port starts at one of four levels and can climb later. The gate checks that the source really reaches the
level it claims.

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

What the last steps check is in [the gate](gate.md). What you read and agree to is in [contracts](contracts.md), and how
an AI can write the proofs in [proofs](proofs.md).

## Several functions in one crate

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
