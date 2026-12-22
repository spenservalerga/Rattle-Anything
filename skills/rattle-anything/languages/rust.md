# Rust to Rattle

Rattle's syntax, type system and standard library follow Rust's, so a Rust port is mostly a
climb up the ladder, not a rewrite.

## Level 0 is often free

`bridge FILE FN --level safe` copies the function into `src/lib.rs`, in Rattle's Rust dialect,
where Rattle proves it memory safe with no contracts. Overflow and bad indices panic, as in a
debug build of Rust, and a panic aborts: there is no unwinding and no `catch_unwind`.

The original is recorded by compiling it with rustc and the same harness as the port: alone if
it builds that way, else in a copy of its crate, with the crate's other modules, dependencies and
default features. The copy is in the port's folder, and the crate itself doesn't change. The harness is a child module of the original's, so private
functions, fields and methods work as they are. A method is bridged as `Type.method`: the
port starts from its body as a free function `type_method`, with the receiver as its first
parameter, `self` renamed to match and `Self` spelled out. The type's associated consts it
uses come along as top-level ones (`Self::MAX` is `STACK_MAX`), as do the file's top-level
consts any port function uses. Calls to the type's other methods then need porting too (or a
`--into` unit of their own). Structs the signature names are read from the file, and the
port gets a copy with public fields (with `#[derive(Drop)]` from L1 up). `Result` errors are
compared by value, so a port must produce the same error, message included; `&mut` parameters
are compared by their value after the call. Enums (unit, tuple and struct variants) are read
from the file too; generic ones need a concrete copy in `--types`. The file's type aliases
without parameters (`type Res = Result<usize, Oops>;`) are spelled out in the signature and
in the port's copy of the body. A function that only builds with a feature that isn't on by
default, or in a procedural macro crate, needs a small program that speaks the wire format
(`--original-cmd`).

## What changes from L1 up

- **Arithmetic and indexing are proof goals.** `a + b` must be shown not to overflow; nothing
  checks it at run time. Use `wrapping_add`, `checked_add` or `saturating_add` where the
  original relies on a panic or wraps in release builds.
- **`as` must fit.** Rust's `x as u8` keeps the low bits; Rattle's is a proof goal that `x`
  fits. Mask first, `(x & 0xFF) as u8`, where the original relies on truncation.
- **Types are linear unless they implement `Drop`.** Write `#[derive(Drop)]` on structs and
  enums, `T: Drop` on type parameters, `Box<dyn S + Drop>`, `impl Fn(u8) + Drop`.
- **Iterator chains, closures that capture `&mut`, `dyn`, `Cell` and match guards** are hard to
  prove things about. Use `for` loops, generics, `&mut` and plain match arms.
- **Raw pointers need a proof by hand** (`rattle/docs/BY_HAND.md`). Prefer indices,
  `split_at_mut` and the library's collections.
- **Not in Rattle:** `static mut`, `union`, `repr(packed)`, `asm!` (Rattle has `asm fn`),
  `core::arch`, `include_bytes!`, procedural macros, build scripts and crates.io.
  `analyze` lists them.
- **`str`, `[T]` and `dyn Trait` aren't types**: `&[T]` and `&str` are library structs.
  Generic code that takes `T: ?Sized` needs rethinking.
- **`lock()` and `join()` don't return a `Result`**, so drop their `unwrap()`.
- **`println!` needs `#[unconfined]`**, which rules out `#[total]` and `ensures`. Keep IO at
  the edges and put contracts on the pure functions it calls.

## Climbing

`rattle-anything level DIR panic-free` and rename `src/lib.rs` to `src/lib.rt`. Keep the body,
add `#![targets("x86_64-linux")]` and `#[never_panics]`, and see which goals the build leaves.
