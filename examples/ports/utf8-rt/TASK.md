# Port `valid_rune`, `rune_len`, `rune_start`, `append_rune`, `full_rune`, `full_rune_in_string`, `decode_rune`, `decode_rune_in_string`, `decode_last_rune`, `decode_last_rune_in_string`, `encode_rune`, `rune_count`, `rune_count_in_string`, `valid`, `valid_string` to Rattle at L3 correct

- Claim when done: always returns, and its result meets the spec, for every unit
- Write the port in `src/lib.rt`, one `pub fn` for each unit. Don't edit `harness/` or the BUILD files.

## Units

- `valid_rune`: `fn valid_rune(r: i32) -> bool`, from `../../originals/utf8.go` (go)
- `rune_len`: `fn rune_len(r: i32) -> i64`, from `../../originals/utf8.go` (go)
- `rune_start`: `fn rune_start(b: u8) -> bool`, from `../../originals/utf8.go` (go)
- `append_rune`: `fn append_rune(p: &[u8], r: i32) -> Vec<u8>`, from `../../originals/utf8.go` (go)
- `full_rune`: `fn full_rune(p: &[u8]) -> bool`, from `../../originals/utf8.go` (go)
- `full_rune_in_string`: `fn full_rune_in_string(s: &[u8]) -> bool`, from `../../originals/utf8.go` (go)
- `decode_rune`: `fn decode_rune(p: &[u8]) -> (i32, i64)`, from `../../originals/utf8.go` (go)
- `decode_rune_in_string`: `fn decode_rune_in_string(s: &[u8]) -> (i32, i64)`, from `../../originals/utf8.go` (go)
- `decode_last_rune`: `fn decode_last_rune(p: &[u8]) -> (i32, i64)`, from `../../originals/utf8.go` (go)
- `decode_last_rune_in_string`: `fn decode_last_rune_in_string(s: &[u8]) -> (i32, i64)`, from `../../originals/utf8.go` (go)
- `encode_rune`: `fn encode_rune(p: &mut [u8], r: i32) -> i64`, from `../../originals/utf8.go` (go)
- `rune_count`: `fn rune_count(p: &[u8]) -> i64`, from `../../originals/utf8.go` (go)
- `rune_count_in_string`: `fn rune_count_in_string(s: &[u8]) -> i64`, from `../../originals/utf8.go` (go)
- `valid`: `fn valid(p: &[u8]) -> bool`, from `../../originals/utf8.go` (go)
- `valid_string`: `fn valid_string(s: &[u8]) -> bool`, from `../../originals/utf8.go` (go)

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
