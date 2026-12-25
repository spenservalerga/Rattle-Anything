# TypeScript and JavaScript to Rattle

Read this before porting a JS or TS function. The original is a function or class at its
module's top level, exported or not. TypeScript files run with Node 22.7 or
later, which strips the types (and transforms parameter properties and enums).

## Types

`bridge` infers the signature from TypeScript types: `number` → `i32` for parameters and
`i64` for results, `boolean` → `bool`, `string` → `&str`/`String`, `T[]` → `&[T]`/`Vec<T>`,
`T | null` and optional parameters → `Option<T>`, `[A, B]` → `(A, B)`, an `interface` or
object `type` → a struct (its `number` fields are `i32`). Plain JavaScript needs `--sig`, which
can also name `char` (a one-character string), `[T; N]`, `Result<T, E>` (a throw is `Err(_)`)
and `&mut` parameters. An array or object parameter that the body changes (`xs.push(..)`,
`xs.sort()`, `xs[i] = ..`, `p.x = ..`) is inferred `&mut` (`&mut Vec<T>` if it can grow or
shrink, else `&mut [T]`), and its value after the call is compared too.

- **`enum`s and string-literal unions** become Rattle enums of unit variants. A TS `enum`'s
  variants keep their member names; a union `"up" | "down-left"` becomes
  `enum Dir { Up, DownLeft }`, and the manifest keeps each string as `#[wire("up")]`.
  Export the `enum`, so the harness can pass its members.
- **Methods** of an exported class are bridged as `Class.method`. The class's typed fields and
  constructor parameter properties (`constructor(public w: number)`) are its struct; an
  instance is made with the class's prototype, so the method may call others. Getters and
  setters need a wrapper. TypeScript files run with `--experimental-transform-types`, which
  Node 22.7 and later have.
- **Type parameters** (`function indexOf<T>(..)`) give a generic port. `T` starts as `PartialEq`, and `Clone` if the
  result has one; give other bounds with `--sig`. `T` is `u8` in the cases unless `--types "type T = String"` says
  otherwise. `===` on two objects asks whether they are the same one, which no port can tell.
- **An interface or base class that the file's classes `implement` or `extend`** gives a port that is generic over a
  trait with its methods. Each such class becomes a struct with an impl to fill in, and the harness makes real
  instances of those. See "Trait objects" in `explain rust`.
- **A JS `number` is a double.** It is exact for integers up to 2^53, so parameters default to
  `i32`, where every value is exact and `|`, `&`, `>>` behave as in JS. If the original works
  on fractions, pass `--sig` with `f64`.
- **Bitwise operators work on 32-bit signed integers.** `x | 0` truncates, `>>>` is unsigned.
  Port them with `i32` and `u32` and the `wrapping_*` methods.
- **Integer overflow doesn't exist in JS**: results grow past 2^31 and lose precision past
  2^53. A result that doesn't fit the Rattle type is recorded as `range`, and so is an integer
  past 2^53, which may already have been rounded.
- **`string.length` counts UTF-16 code units; Rattle strings are UTF-8 bytes.** `"🦀".length`
  is 2 in JS, 4 bytes in Rattle, and 1 char.
- **`-0` and `NaN`.** The wire format keeps `-0.0` distinct from `0.0`. A JS integer result of
  `-0` is recorded as `0`. Plain Rattle `f64` arithmetic owes a proof that no NaN appears; use
  `std::num::MaybeNan<f64>` where the original can produce one.
- **`%` truncates like Rust's**, but `Math.floor(a / b)` floors: use `div_euclid` for negatives.
- **Thrown errors become failures**, as for Python: at L0 they match a panic, and from L1 up
  the port returns `Option`/`Result` or excludes those inputs.
- **`undefined` and `null`** both mean `None`.

## Constructs

| JS | Rattle |
| --- | --- |
| `arr.map(f)`, `arr.filter(f)` | a `for` loop that pushes |
| `arr.reduce(f, init)` | a `for` loop with an accumulator and an invariant on it |
| `Math.max(a, b)` | `a.max(b)` |
| `s.includes(t)` | `s.contains(t)` |
| `Map` / object as a map | `HashMap` |
