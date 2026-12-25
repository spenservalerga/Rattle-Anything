# Port `position`, `largest`, `count_larger` to Rattle at L3 correct

- Claim when done: always returns, and its result meets the spec, for every unit
- Write the port in `src/lib.rt`, one `pub fn` for each unit. Don't edit `harness/` or the BUILD files.

## Units

- `position`: `fn position<T: PartialEq>(items: &[T], wanted: &T) -> Option<usize>`, from `../../originals/any_type.rs` (rust)
  - Generic: in the recorded cases `T` is `String`; a proof is for every `T: PartialEq`.
- `largest`: `fn largest<T: Ord + Clone + ExactClone + Drop>(items: &[T]) -> Option<T>`, from `../../originals/any_type.rs` (rust)
  - Generic: in the recorded cases `T` is `String`; a proof is for every `T: Ord + Clone`.
- `count_larger`: `fn count_larger<S: Shape>(shapes: &[S], than: &S) -> usize`, from `../../originals/any_type.rs` (rust)
  - Generic: in the recorded cases `S` is `AnyShape`, which is `Square` or `Rect`; a proof is for every `S: Shape`.

Each command below works on every unit; add `--unit NAME` for one.

## The loop

```sh
rattle-anything record .            # once: ground truth from the original
rattle-anything bugs .              # where the original goes wrong: show the user, who decides what the port does
rattle-anything diff . --runner preview   # seconds: behavior only, contracts stripped
rattle-anything lint .              # Rattle traps in the port, specs and BUILD files
rattle-anything goals .             # what Rattle can't prove yet; --function NAME shows the facts
rattle-anything diff .              # through Rattle's own build
rattle-anything contract review .   # the contract in plain words, which you write above each clause
rattle-anything contract lock .     # the user reads that review and the original, then locks them
rattle-anything mutate .            # planted bugs: each must fail the cases or the proof
rattle-anything gate .              # done only when this passes
```

## Rules

- Match the original on every recorded case. Where it fails (an exception, a value outside the type), a port that can't panic leaves the input out with a `requires`, or returns Option/Result. The user accepts how many inputs are left out.
- Never get a pass by weakening a contract, strengthening a `requires`, or adding `proved = False`, `unproved` or `axioms`. If a goal can't be proved, say which and why.
- Don't edit the spec, the contract or the original after `contract lock`, or the lock itself. The gate compares them with the lock, and only the user relocks.
- A contract can be too weak and still prove. `mutate` plants bugs; each must fail.

## Rattle habits

- `+`, `-`, `*`, `[i]`, `as` and float operators are proof goals: nothing checks them at run time. Use `wrapping_add` and friends where the original wraps.
- Prefer `for` loops and indices to iterator chains and closures, which are hard to prove things about.
- Every loop needs an invariant in `proofs/Invariants.antt`; a `while` in total code also needs a measure.
- Structs and enums are linear unless they `#[derive(Drop)]`.
- Clauses are AnTT: `length xs.now`, not `xs.len()`; `≡`, not `==`; `x <ℤ pos 100` for signed values.
- In a spec's body, test signed values with `ltb_ℤ`, `leb_ℤ`, `eqb_ℤ` (from `RattleIntegers.Integer`), which give a `Bool` for `cond`; `<ℤ` is a type, for clauses and proofs.
- Read the `rattle` skill (skills/rattle/SKILL.md in Rattle's folder, which `rattle-anything toolchain status` names) before writing contracts or proofs.
