# Languages and types

[All docs](README.md)

## Originals

Python, TypeScript/JavaScript, Rust, Go and C originals are recorded by built-in harnesses: a
Go function is copied into a throwaway `main` package beside a generated harness, and a C file
is `#include`d by one (`explain go`, `explain c`). Both read the file's structs; a pointer to
one, a Go slice the body changes, or a C `(T *xs, size_t n)` pair is compared after the call,
and a Go method is bridged as `Type.Method`. `rattle-anything explain python`, `typescript`,
`rust`, `c` and `go` have what to know about porting from each.

## Functions in any other language

A whole program in any language needs only the command that runs it (`--program-cmd`). For a function in any other
language, write a small program that reads cases on stdin and answers on stdout in the wire format, and pass it with
`--original-cmd`:

```text
request    <id> TAB <arg> TAB ...       ints as decimal, bools t/f, strings x<hex>, lists [a,b],
response   <id> TAB ok TAB <value>      options n / s<v>, f64 d<16 hex digits of its bits>,
                                        chars c<n>, tuples (a,b), structs {a,b}, results k<v> / e<v>,
                                        enums v<variant index>{fields}
```

`rattle-anything explain wire` has the full format.

## Types that work

The wire format covers integers, `bool`, `f64`, `char`, `String`/`&str`, `Vec<T>`/`&[T]`, `[T; N]`, tuples, `Option<T>`,
`Result<T, E>`, plain structs, enums (no generics) and `()`, for free functions and methods; `&mut` parameters are
compared by their final value. A generic function's port is generic too, and one that takes trait objects is generic
over the trait: the cases try one type, and the proof is for all. Objects that a function returns or changes, traits
with type parameters of their own, Go interfaces and IO need a wrapper. The preview can't compile code that only Rattle
has, such as `std::slot`, `&pin` or vectors (`std::simd`).
