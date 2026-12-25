# Answering Rattle's proof goals

`bazel build //:port` (the gate's `proofs` step) either passes or prints, for each function,
the goals its tactic didn't prove: the goal, the facts known at that point (`known.STEP.FIELD`)
and a stub to answer it with. While you work, `rattle-anything goals DIR` lists the open goals in
seconds, and `--function NAME` shows one function's with all of that. It runs Rattle's own loop,
`bazel run //:port.dev`. `rattle-anything prove DIR` shows them all with the contract and this guide, and once none is open it
runs the whole gate. Rattle's own skill (`skills/rattle` in its repository) is the reference;
these are the patterns that proved ports from Python, TypeScript, Rust and Go.

## First ask whether the goal is false

A goal the tactic can't prove may be one that doesn't hold. The `wc` program's `i32` counters
gave an overflow goal at L1, and it was true: a long enough input overflows them. The fix was
in the code (`usize` counters) and an invariant that bounds them by the input's length, not in
a proof. Change the code or its contract only if the original's behavior allows it, then
record and diff again.

## Loops need invariants

Write them in `proofs/Invariants.antt`; the generated template shows the shape. A record
field per loop, named after its `for` variable or the first variable of its condition:

```text
from Rattle.port.crate.given use count_zeros-given
from Rattle.port.specs use count_zeros as count_zeros-spec

abbrev pub count_zeros {𝓁} : count_zeros-given {𝓁, _}
count_zeros = record {
  loop-x = λ now. (now.n + count_zeros-spec now.x-iterator ≡ count_zeros-spec now.xs.now)
    × (now.n + length now.x-iterator ≤ length now.xs.now);
}
```

- Over a slice, `for x in xs` gives `now.x-iterator`, the list of what is left. State the
  invariant on it: what is done, with the spec of what is left, gives the whole.
- A `while` or `loop` in total code needs a measure too, a number that falls: `scan-measure =
  λ now. length now.needle - now.i`. In a measure a reference is its value, with no `.now`.
- A counter needs a bound (the second half above), or its `+ 1` is an overflow goal.
- A copy loop: `loop-b = λ now. now.out ++ now.b-iterator ≡ now.p.now`.
- An invariant keeps only what it says: lengths and bounds you need later go in it too.

## Teach the default tactic

`proofs/Lib.antt` starts with `pub from Rattle.core.specs.Lemmas.Auto use auto as
default_tactic`. `auto` knows integers, lengths and bit bounds, not list laws or what a mask
computes. Replace the line with a rule set, and put any lemma of your own above it, `pub`:

```text
from Rattle.core.specs.Lemmas.Auto use auto
from native.Bits use bit_and-two-pow-sub-one, mul-two-pow-bit_or

pub lead2 : (y : ℕ) → y < 32 → bit_or 192 y ≡ 192 + y
lead2 y h = mul-two-pow-bit_or 5 6 y h

pub low6 : (x : ℕ) → bit_or 128 (bit_and x 63) ≡ 128 + x % 64
low6 x = ap (bit_or 128) (bit_and-two-pow-sub-one 6 x) ∙ mul-two-pow-bit_or 6 2 (x % 64) (omega)

pub ruleset default_tactic = (auto, append-nil, append_assoc, lead2, low6)
```

- Several `push`es, or `++` in a spec: add `append-nil` and `append_assoc`.
- Bit operations: `native.Bits` has the laws. `bit_and-two-pow-sub-one k n` is
  `n & (2^k - 1) ≡ n % 2^k`; `mul-two-pow-bit_or k a b` is `b < 2^k → (a * 2^k) | b ≡ a * 2^k
  + b`; `bit_and_step` peels one bit. A small lemma for each shape the code uses, added to the
  rule set, proved all of Go's `utf8.AppendRune` with no per-goal answers.
- Every `from` line stands above the file's first declaration, `needs` imports included.

## Answering one goal

The error prints a stub. Import the goal's type and give the answer, using the facts by the
names the error printed:

```text
from Rattle.port.crate.needs use rune_start-returns-goal

pub rune_start-returns {𝓁} : rune_start-returns-goal {𝓁}
rune_start-returns known = grind (top_two known.args.b, known.ranges.b)
```

`omega` treats each term it doesn't understand as an unknown number of its own. `bit_and (b /
2 / 2) 48` and `bit_and (b / 4) 48` are two unknowns to it, so a chain of lemma instances must
spell its terms the same way. Name each step with `let` and nest them as the lemmas produce
them:

```text
top_two : (b : ℕ) → bit_and b 192 ≡ b / 64 % 4 * 64
top_two b =
    let h1 = b / 2 in
    let h2 = h1 / 2 in
    ...
    let s1 : bit_and b 192 ≡ bit_and h1 96 * 2 = omega (bit_and_step b 192) in
    let s2 : bit_and h1 96 ≡ bit_and h2 48 * 2 = omega (bit_and_step h1 96) in
    ...
    let low : bit_and h6 3 ≡ h6 % 4 = bit_and-two-pow-sub-one 2 h6 in
    omega (s1, s2, s3, s4, s5, s6, low)
```

## Generic functions

An invariant and an answer get the type's operations first: `g.T-PartialEq.eq`, `g.T-Ord.cmp`, `g.S-Shape.area`.

```text
abbrev pub position {𝓁} : (g : _) → position-given {𝓁, _} g
position g = record { scan = λ now. .. g.T-PartialEq.eq ..; .. }

position-returns-then-eq g known = ..
```

- Lemmas about lists of `T` need `{𝓁}` and `{T : Type 𝓁}`. The library's `at_bound` and `drop_next` are only for numbers
  and the like, so write your own, as in `examples/ports/any-type-rt/proofs/Lib.antt` (`in_list`, `next_item`).
- `x == y` gives `known.eq.ensures.value`, about `T-PartialEq.eq`. `x < y` gives a fact on `partial_cmp`, and
  `g.T-Ord.matches_partial_cmp x y` leads from there to `T-Ord.cmp`.
- A clone: with `T: ExactClone`, `g.T-Clone-exact (Unit {𝓁}) x copy known.clone.ensures.value` is `copy ≡ x`.
- `is_lt` and `is_le` (from `Rattle.core.specs.cmp`) take an `Option Ordering`: `is_lt (Some (cmp x y))`.
- A trait method's own clause gives `known.area.ensures.value`, and an impl's `ghost area` has to be what its body
  returns, which the default tactic mostly proves.

## Goals from the code itself

- **`as` must fit.** `x as u8` is a goal that `x < 256`, and `r as u32` one that `r ≥ 0`, where
  Go, C and Rust keep the low bits. Mask first, `(i & 0x3F) as u8`, and spell out the negative
  case, `if r < 0 { 0xFFFF_FFFF } else { r as u32 }`. A shift `x >> k` on `u32` is `x / 2 ^
  k`, which the tactic bounds by itself.
- **Arithmetic** at L1 and up: every `+`, `-`, `*` is a goal that it doesn't overflow. Bounds
  come from `requires`, from invariants, or from earlier branches.
- **Struct types** need `#[derive(Drop)]` from L1 up.

## Specs that prove

- Write `abbrev pub`, so that tactics see inside, and state what the original returns, not how
  the port computes it: `rune_start b = not (leb 128 b && ltb b 192)`, not the mask.
- Signed values are `ℤ`: literals are `pos 55296` and `neg_ℤ (pos 1)`, comparisons `ltb_ℤ`
  and `leb_ℤ`, and `magnitude r` is the `ℕ` of a non-negative one.
- Lists are `x ∷ y ∷ []`; a `&str` is its UTF-8 bytes, so a spec over text recurs on a byte
  list.
- For fast code, claim the plain rules in `specs/Lib.antt`, and put the formulas that the code computes
  in a second file for its private functions: `pub mod Words` and `pub use Rattle.port.specs.Words as
  words` in `specs/Lib.antt` let clauses say `specs.words.x`. Then prove in `proofs/`, about lists and
  numbers alone, that the formulas give what the rules say.
- A vector (`u64x4`) is the list of its lanes. `from_slice` gives `take 4 xs.now`, and an operator
  `zip_with`. Contract the helpers as `f 0 ∷ f 1 ∷ f 2 ∷ f 3 ∷ []`, with `f k` what one word would be.
  Only Rattle's own build has vectors, so use `--runner rattle` or `unproved`, not `preview`.
- A spec that matches on the port's enums imports their variants; bridge writes that import.

## After it proves

Run `mutate --proofs`: each planted change must fail the cases or the proof. One that STILL
PROVES means the contract lets a wrong program through. One marked `same` proves a contract that
fixes a total function's result (`ensures { result ≡ .. }`), so it computes the same function:
`AppendRune` has one, a guard that Go's own code makes redundant.

"Refused by the proof" says that Rattle didn't accept the changed port with the proofs there are. That can
be because a goal is false, or only because a proof names a condition that the change renames: `if due > 0`
is `if-due-gt0` in a proof. For a mutant that the cases miss, look at which it is before you call it a bug.
