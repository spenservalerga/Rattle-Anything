# Go to Rattle

## Recording a Go original

`bridge FILE.go Func` reads `func Func(...)`. The harness is built with `go build` as one more
file of the original's package, so the package's other files, the module's dependencies and
`internal` packages work. It's an overlay: Go sees it in the package's folder, and the folder
itself doesn't change. Without a `go.mod`, a copy of the package's files is built as package
`main`, with the standard library only. The port's function is named in snake case:
`ParsePort` becomes `parse_port`. `bridge FILE.go --all` ports every function and method in
the file that it can, skipping `main` and `go test`'s `TestX`, `BenchmarkX`, `ExampleX` and
`FuzzX`.

| Go | Rattle |
| --- | --- |
| `int`, `int64` / `int32`, `int16`, `int8` | `i64` / `i32`, `i16`, `i8` (Go's `int` is 64 bits here) |
| `uint`, `uint64`, `uint32`, `uint16`, `uint8`/`byte`, `uintptr` | `u64`, `u32`, `u16`, `u8`, `usize` |
| `bool`, `float64`, `string`, `rune` | `bool`, `f64`, `&str`/`String`, `char` |
| `[]T`, `[N]T` | `&[T]` as a parameter, `Vec<T>` as a result; `[T; N]` |
| `(T, error)` / `error` | `Result<T, String>` / `Result<(), String>`, the error compared by its `Error()` text |
| `(A, B, ...)` | a tuple `(A, B, ...)` |
| `type P struct {...}` declared in the package | `P` with snake-case fields; `&P` as a parameter |
| `*P`, a pointer to such a struct, as a parameter | `&mut P`, its value compared after the call |

A `rune` is any `int32`, but `char` holds only Unicode scalar values, so a rune parameter
typed `char` is never tried with a negative value, a surrogate or one past `0x10FFFF`, and
bridge says so. For a function that checks or encodes runes, such as `utf8.ValidRune`, bridge
with `--sig` and `i32` in place of `char`.

A Go `string` can hold any bytes, and `&str` only UTF-8. A string parameter typed `&str` is only tried with
valid text. For a function that has to cope with other bytes, such as `utf8.ValidString`, bridge with
`--sig` and `&[u8]` for the string, or `Vec<u8>` where it is the result.

A struct's fields must have the types above (another of the file's structs included). Field
tags are ignored, and `X, Y int` is two fields. The struct is written and read by field name,
so unexported fields work: the harness is in the same package.

A method is bridged as `Type.Method`: `bridge tally.go Tally.Bump` gives
`fn tally_bump(tally: &mut Tally, times: i64) -> i64`. The receiver is the port's first
parameter, `&mut` for a pointer receiver (compared after the call) and `&` for a value one.

A panic is recovered and recorded as a failure, like an exception. Maps, pointers to anything
but the file's structs, interfaces and generic types need a wrapper
function with one of these shapes, or `--original-cmd`.

A generic function gets a generic port: `any` is no bound, `comparable` is `PartialEq` and `cmp.Ordered` is `Ord`
(so not floats, which have no total order). Where the result has a `T`, the port also asks for `Clone`, since Go copies
values with no word of it. The harness calls the original with the type that stands in for `T` in the cases,
`u8` unless `--types "type T = String"` says otherwise. For another constraint, give `--sig "fn f<T: ..>(..)"`.

## Semantics that make recorded cases differ

- **Integer overflow wraps silently** in Go. In Rattle it panics (L0) or is a proof goal; use
  `wrapping_*` where the original relies on wrapping.
- **Conversions truncate** in Go (`byte(x)`, `uint32(r)` of a negative rune). Rattle's `as`
  must fit, a proof goal like any other: mask first, `(x & 0x3F) as u8`, and spell out the
  negative case, `if r < 0 { 0xFFFF_FFFF } else { r as u32 }`.
- **Integers wrap around with no word** in Go. `rattle-anything bugs` notes where, in a rewritten copy of the
  package, and names the line. The original's own files don't change.
- **`/` and `%` truncate toward zero**, as in Rust; division by zero panics in both.
- **`len(s)` counts bytes**, as `s.len()` does. Ranging over a string yields runes and
  replaces invalid UTF-8 with U+FFFD; `s.chars()` in Rust never sees invalid UTF-8.
- **`strconv.Atoi`** accepts a leading `+` or `-`, as Rust's `parse` does, but its errors are
  `strconv.Atoi: parsing "x": invalid syntax`: a port must produce the same text.
- **Slices share memory.** A function that changes its slice parameter's elements changes
  the caller's. `bridge` infers `&mut [T]` when the body assigns an element (`xs[i] = ..`,
  `xs[i] += ..`, a swap), or passes the slice first to `copy`, `sort.*` or `slices.Sort`,
  `SortFunc` or `Reverse`, so the final contents are compared. Otherwise give `&mut [T]` with
  `--sig`. An `append` alone leaves the caller's slice as it was.
- **A `nil` slice and an empty slice** both record as `[]`.
