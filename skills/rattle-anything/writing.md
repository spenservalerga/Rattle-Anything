# Writing a program in Rattle from scratch

For a new program, with no original to port. `rattle-anything` builds and runs it with Rattle's
compiler alone, without Bazel:

```sh
rattle-anything toolchain install          # once: Rattle's source and compiler, about 1 GB
rattle-anything run main.rs ARGS           # build and run
rattle-anything run --release main.rs      # optimized
rattle-anything build --release main.rs    # writes ./main
```

`main.rs` holds `fn main`, and `mod name;` finds the program's other files as in Rust.

**Nothing is proved by these commands.** They build with `--unproved`, for which Rattle "makes
no guarantees", not even memory safety. Say so when you hand over the program, and see
[Proving parts of it](#proving-parts-of-it).

**The program runs only on x86-64 Linux**, on a processor with AVX2 (Intel since Haswell, AMD
since Zen). Rattle has no other target: no phones, no macOS, no native Windows, no WebAssembly.
Tell the user before you start on a game or an app. The file is static and depends on nothing
else, so it can be copied to another such machine or serve a page that other devices open.

## Two kinds of file

- **`.rs` is Rattle's Rust dialect.** Write ordinary Rust. Overflow, a bad index and a division by
  zero panic, in release builds too. Start here.
- **`.rt` is Rattle itself**, which can have contracts and proofs. `#![dialect(Rust)]` at its top
  gives it the dialect's rules.

`$(rattle-anything toolchain path)` is Rattle's own folder. `rattle/docs/GUIDE.md` is the
language, `rattle/tests/dialect/README.md` is how the dialect differs from Rust, and
`rattle/library` is the standard library's source: search it before you assume that a method is
missing or present.

## What there is

`Vec`, `String`, `Box`, `Rc`, `Arc`, `HashMap`, `BTreeMap`, iterators, closures, traits, `dyn`,
`?` with `Box<dyn Error>`, `macro_rules!`, `format!`, files, standard input, TCP and Unix
sockets, `Instant`, atomics, `OnceLock`, `Mutex`, `mpsc`, `thread::spawn` and `thread::scope`,
`include_str!`, floating-point maths, and `std::simd` without a nightly compiler.

## What there isn't

| Missing | In its place |
| --- | --- |
| crates from crates.io, build scripts, procedural macros | write it, or port the function you need |
| `std::process::Command` | nothing: a program can't start another |
| C libraries, `extern "C"` | nothing in these builds |
| `core::arch` intrinsics, `asm!` | `std::simd` |
| `static mut`, `union` | an atomic, a `Mutex` or a `OnceLock` in a `static`; an `enum` |
| `include_bytes!` | `include_str!` for text, or read the file |
| unwinding | a panic prints its message and kills the process with SIGILL (status 132 in a shell). No destructor runs, and `catch_unwind` catches nothing. |

With no C libraries there is no window, sound or GPU library to call. Draw into a buffer and write
it to standard output or a file, or serve it over a socket.

## Vectors (`std::simd`)

`use std::simd::prelude::*;` as in nightly Rust, with gaps:

| Missing | In its place |
| --- | --- |
| `a.to_bits()`, `Simd::from_bits` | `unsafe { std::mem::transmute(a) }`, to the integer vector of the same width |
| `a.simd_clamp(lo, hi)` | `a.simd_max(lo).simd_min(hi)` |
| `Simd::gather_or_default` | `Simd::gather_or(&slice, indices, Simd::splat(0.0))` |
| a vector in a `const` | an array in the `const`, and an `#[inline(always)]` function that makes the vector |
| `i32` lanes `.cast::<usize>()` | `to_array()` and cast each |

**A cast of lanes between `f32` and `i32` is slow**: it is done one lane at a time. In a loop over
`f32x8` it cost 6 to 8 ns, where the multiply, add and minimum beside it took 3 ns together.
For whole numbers below 2^22 either way from zero, two additions do the same in about 2 ns:

```rust
type F = Simd<f32, 8>;
type I = Simd<i32, 8>;
const MAGIC: f32 = 12582912.0; // 1.5 * 2^23: a float this large has no bits below 1

fn to_int(a: F) -> I {
    let shifted: I = unsafe { std::mem::transmute(a + F::splat(MAGIC)) };
    shifted - I::splat(MAGIC.to_bits() as i32)
}

fn to_float(k: I) -> F {
    let shifted: F = unsafe { std::mem::transmute(k + I::splat(MAGIC.to_bits() as i32)) };
    shifted - F::splat(MAGIC)
}
```

`to_int` rounds to the nearest whole number, where a cast cuts toward zero. A cast between `u32`
and `i32` lanes costs nothing.

## Threads

A `thread::scope` starts new threads each time, at 50 to 100 µs for four on an idle
machine and more on a busy one. For work that comes back many times a second, start the threads once and hand them work through a `Mutex` and a
`Condvar`, or `mpsc`.

## Proving parts of it

Most of a program that draws, waits and reads needs no proof, and its rules often do: a score, a
collision test, a parser. Keep those as functions without IO, in a crate of their own with a
Bazel `rattle_library`, and write what each must return as an `ensures`. Rattle's skill
(`skills/rattle/SKILL.md` in its folder) has the files to write and the loop, and
[proofs.md](proofs.md) has patterns that answered real goals. What `bazel build` accepts there is
proved. The program that `rattle-anything build` makes still isn't, even with the same functions in
it.

The gate compares a port with an original, so it doesn't apply to new code. If a trusted version of
a function exists in Python, C, Go, Rust or TypeScript, `bridge` it, and the whole ladder does.
