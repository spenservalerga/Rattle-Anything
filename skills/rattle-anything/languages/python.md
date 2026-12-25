# Python to Rattle

Read this before porting a Python function. It lists how Python's constructs map to Rattle and
the traps that make recorded cases differ.

## Recording a Python original

A file of a package is imported as part of it, so its relative imports work; any other file is
loaded alone. Either way `python3` needs what the original imports: activate its virtual
environment first. Importing runs the package's `__init__.py`.

## Types

`bridge` infers the signature from type hints: `int` → `i64`, `bool`, `float` → `f64`,
`str` → `&str` (or `String` when returned), `list[T]` → `&[T]` (or `Vec<T>`),
`bytes` → `&[u8]` (or `Vec<u8>`), `Optional[T]` / `T | None` → `Option<T>`, `tuple[A, B]` → `(A, B)` (borrowed as a
parameter), a `@dataclass` or `NamedTuple` class → a struct with the same fields. The
file's aliases (`Name: TypeAlias = ..`, `NewType`, `type Name = ..`) are followed. Unhinted
parameters need `--sig`, which can also name `char`, `[T; N]` and `Result<T, E>`.

- **A struct parameter is built from the class** when the module defines one by that name
  (`Point(x=.., y=..)`), else passed as a dict. A struct result is read by attribute or key.
- **`Result<T, E>` results**: a returned value is `Ok`, and an exception is `Err(_)`, which
  matches any `Err` the port returns. That is how a port that can't panic keeps the original's
  failures: return `Err` where Python raised.

- **Type parameters** (`T = TypeVar("T")`, `def last[T](..)`) give a generic port. `T` starts as `PartialEq`, and `Clone`
  if the result has one. If the function orders its items, say so: `--sig "fn best<T: Ord + Clone>(xs: &[T]) -> Option<T>"`.
  `T` is `u8` in the cases unless `--types "type T = String"` says otherwise.
- **A base class, `ABC` or `Protocol` as a type** gives a port that is generic over a trait with its methods. Each
  dataclass in the file that names it as a base becomes a struct with an impl to fill in, and the harness makes real
  instances of those. See "Trait objects" in `explain rust`.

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
- **`Enum` classes** (`Enum`, `IntEnum`, `StrEnum`, `Flag`) become Rattle enums of unit
  variants with the members' names (`Light::RED`); the harness passes and compares members,
  not their values.
- **Methods** are bridged as `Class.method` when the class is a dataclass or `NamedTuple` (or
  its fields are given with `--types`): the harness builds the instance from the fields with
  `Class(**fields)` and calls the method on it, and the port takes it as a first parameter.
  `@staticmethod`s have no receiver; `@classmethod`s and `@property`s need a wrapper.
- **Mutation of arguments** is recorded for `&mut` parameters: the list's value after the
  call is compared as well as the return value. A list or dataclass parameter that the body
  changes (`xs.append(..)`, `xs.sort()`, `xs[i] = ..`, `del xs[i]`, `p.x = ..`) is inferred
  `&mut`: `&mut Vec<i64>` if it can grow or shrink, else `&mut [i64]`. If the change happens
  out of sight (in a helper the list is passed to), give it:
  `--sig "fn push_sorted(xs: &mut Vec<i64>, x: i64)"`.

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
