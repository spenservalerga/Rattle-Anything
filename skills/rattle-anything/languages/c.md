# C to Rattle

C ports gain the most from Rattle: memory safety comes free at L0, and every overflow, bad
index and out-of-bounds pointer becomes either a panic (L0) or a proof goal (L1 up).

## Recording a C original

`bridge FILE.c FN` reads the function's definition and builds a harness with `cc` that
`#include`s the file (a `main` in it is renamed out of the way), so `static` functions work.
The original must compile from its one file, the headers it includes and the C standard library.
Other functions of the file may call into the rest of its library, as long as this one doesn't.
Typedefs and macros in its headers are followed (`uLong`, `API(int)`).

| C parameter | Rattle |
| --- | --- |
| `int8_t`..`uint64_t`, `char`, `short`, `int`, `long`, `long long`, `size_t`, `ssize_t` | the integer of that width on x86-64 Linux (`int` is `i32`, `long` is `i64`, `char` is `i8`) |
| `bool` / `_Bool`, `double` | `bool`, `f64` |
| `const char *s` | `s: &str` (a string holding a NUL byte can't be passed, so such inputs are left out) |
| `const T *xs, size_t n` | `xs: &[T]`, the length taken from the slice |
| `T *xs, size_t n` | `xs: &mut [T]`, compared by its contents after the call |
| `struct point p`, a struct of the file by value | `p: &Point` |
| `const struct point *p` | `p: &Point` |
| `struct point *p` (not const) | `p: &mut Point`, compared after the call |
| `size_t *len` or `int *len`, last, in a function that returns `T *` | nothing: it says how long the list is that comes back |

A return type is an integer, `bool`, `double`, `void`, `char *` (read as a string), or one of
the file's structs by value. A function that returns `T *` and says how long it is through its last parameter, such as
`unsigned char *pack(const int *xs, size_t n, size_t *len)`, gives an `Option<Vec<T>>`, with `None` for NULL. If it never
returns NULL for a failure, `--sig` can say `Vec<T>`. The harness frees nothing.

Structs are read from `struct NAME { .. };` and `typedef struct [TAG] { .. } NAME;` in the
file. Their fields must be the scalars above or another of these structs; a struct with a
pointer, array or bit field is left out. The Rattle name is the typedef's name, or else the
tag, in CamelCase without a trailing `_t`. A name that would shadow `Box`, `Vec`, `String`,
`Option` or `Result` gets a `T`: `box_t` is `BoxT`. Field names stay as they are, with a `_`
after a Rust keyword.

Other shapes (arrays of structs, pointers without a length, other output pointers to scalars,
callbacks) need a wrapper function in C with one of these signatures, or `--original-cmd`.

## Semantics that make recorded cases differ

- **Signed overflow is undefined in C.** The recording shows what this build did, which may
  differ at another optimization level. A port must not overflow at all from L1 up: say what
  the original means (`wrapping_add` if it relies on two's complement, a wider type, or a
  `requires` that keeps inputs in range, which the user accepts).
  `rattle-anything bugs` finds inputs where it happens, with reads outside an array and other undefined
  behavior, by building the original with the compiler's sanitizers. With Clang's it also shows unsigned
  numbers that wrap around and conversions that cut one off. Saying which lines the inputs reach takes `objdump` or
  `llvm-objdump` as well.
- **Unsigned arithmetic wraps** in C. In Rattle `a - b` on unsigned values panics (L0) or is a
  proof goal; use `wrapping_sub` where the original wraps.
- **Casts truncate** in C (`(uint8_t)x`). Rattle's `as` must fit, a proof goal like any other:
  mask first, `(x & 0xFF) as u8`.
- **`/` and `%` truncate toward zero**, as in Rust. Division by zero is undefined in C and a
  panic or proof goal in Rattle.
- **Integer promotion:** `uint8_t + uint8_t` is an `int` in C. Widen before adding, as C does.
- **`char` is signed** on x86-64. Bytes above 127 compare as negative in the original.
- **Strings are bytes.** `strlen` counts bytes up to the first NUL; Rattle's `&str` is UTF-8
  and `s.len()` counts bytes too.
- A crash (SIGSEGV, an assertion) is recorded as a failure, like an exception.
