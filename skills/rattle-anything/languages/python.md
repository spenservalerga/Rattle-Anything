# Python to Rattle

Read this before porting a Python function. It lists how Python's constructs map to Rattle and
the traps that make recorded cases differ.

## Types

`bridge` infers the signature from type hints: `int` → `i64`, `bool`, `float` → `f64`,
`str` → `&str` (or `String` when returned), `list[T]` → `&[T]` (or `Vec<T>`),
`Optional[T]` / `T | None` → `Option<T>`. Unhinted parameters need `--sig`.

- **Python ints never overflow; Rattle's do.** Pick the narrowest type that holds every real
  value, and pass it with `--sig`. A result that doesn't fit is recorded as `range`, and a
  panic-free port must leave such inputs out with a `requires` (the user accepts how many).
- **`bool` is an `int` in Python.** A function hinted `-> int` that returns `True` is recorded
  as a value outside the type.
- **`len(s)` counts code points; Rattle strings are bytes.** `len("é")` is 1 in Python and
  `"é".len()` is 2 in Rattle, and slicing by index differs the same way. Work on
  `s.chars()` or `s.as_bytes()` on purpose, and let the recorded non-ASCII cases decide.
- **`%` and `//` floor toward negative infinity; Rust's `%` and `/` truncate toward zero.**
  `-7 // 2` is -4 in Python and `-7 / 2` is -3 in Rattle. Use `div_euclid` / `rem_euclid`
  where the original's operands can be negative.
- **`round()` rounds half to even.** `round(2.5)` is 2. Rattle's `f64::round` rounds half away
  from zero.
- **Exceptions become failures.** At L0, a Python exception matches a Rattle panic. From L1
  up the port can't panic: return `Option`/`Result`, or exclude those inputs with a `requires`.
- **Mutation of arguments** isn't recorded: the harness compares return values only. If the
  original mutates a list in place, port a function that returns the new list.

## Constructs

| Python | Rattle |
| --- | --- |
| `for x in xs:` | `for &x in xs` over a slice; the easiest loop to prove |
| `for i in range(n):` | `for i in 0..n`, or a `while` with a label in total code |
| list comprehension | a `for` loop that pushes; iterator chains are hard to prove |
| `dict` | `std::collections::HashMap`, with the `with_maps` lemmas |
| `sorted(xs)` | `let mut v = xs.to_vec(); v.sort();` (check what `sort`'s contract says) |
| `min(a, b)` | `a.min(b)`; in a clause `min a b` |
| recursion | fine; a total port needs `abbrev pub f-size` in Invariants.antt |

## Contracts

Write the spec in `specs/Lib.antt` as a plain recursive definition that mirrors what the
Python returns, not how it computes it. Python `x // 2` on a non-negative `int` is `x / 2` on
`ℕ`; on negatives use `ℤ` and the signed lemmas.
