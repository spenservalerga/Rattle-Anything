# Go to Rattle

## Recording a Go original

`bridge FILE.go Func` reads `func Func(...)` (not a method) and copies the file into a
throwaway module as package `main`, beside a generated harness, and builds it with `go build`.
The original must build alone with the standard library. The port's function is named in
snake case: `ParsePort` becomes `parse_port`.

| Go | Rattle |
| --- | --- |
| `int`, `int64` / `int32`, `int16`, `int8` | `i64` / `i32`, `i16`, `i8` (Go's `int` is 64 bits here) |
| `uint`, `uint64`, `uint32`, `uint16`, `uint8`/`byte`, `uintptr` | `u64`, `u32`, `u16`, `u8`, `usize` |
| `bool`, `float64`, `string`, `rune` | `bool`, `f64`, `&str`/`String`, `char` |
| `[]T`, `[N]T` | `&[T]` as a parameter, `Vec<T>` as a result; `[T; N]` |
| `(T, error)` / `error` | `Result<T, String>` / `Result<(), String>`, the error compared by its `Error()` text |
| `(A, B, ...)` | a tuple `(A, B, ...)` |

A panic is recovered and recorded as a failure, like an exception. Structs, maps, pointers,
interfaces, methods and generics need a wrapper function with one of these shapes, or
`--original-cmd`.

## Semantics that make recorded cases differ

- **Integer overflow wraps silently** in Go. In Rattle it panics (L0) or is a proof goal; use
  `wrapping_*` where the original relies on wrapping.
- **`/` and `%` truncate toward zero**, as in Rust; division by zero panics in both.
- **`len(s)` counts bytes**, as `s.len()` does. Ranging over a string yields runes and
  replaces invalid UTF-8 with U+FFFD; `s.chars()` in Rust never sees invalid UTF-8.
- **`strconv.Atoi`** accepts a leading `+` or `-`, as Rust's `parse` does, but its errors are
  `strconv.Atoi: parsing "x": invalid syntax`: a port must produce the same text.
- **Slices share memory.** A function that changes its slice parameter changes the caller's;
  give the signature `&mut [T]` with `--sig` so the final contents are compared.
- **A `nil` slice and an empty slice** both record as `[]`.
