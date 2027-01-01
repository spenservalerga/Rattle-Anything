<h1 align="center">Rattle Anything</h1>

<p align="center"><b>Port code to Rattle, and prove it.</b></p>

<p align="center">
  <img src="examples/media/ship.gif" width="720" alt="A thousand ships whose pilots steer at the rock of a cave. Without a guard all of them crash. With a proved guard none does.">
</p>

<p align="center">1,000 pilots who want to crash. Without the guard they all do, within seconds. With it nobody can,<br>
in any cave, however they steer: that is proved. <a href="examples/README.md#a-ship-that-nobody-can-crash">How it
works.</a></p>

[Rattle](https://github.com/anthropics/rattle) is Anthropic's Rust-like language whose programs come with machine-checked
proofs. Rattle Anything moves functions and whole programs into it from Python, TypeScript/JavaScript, Rust, Go and C:

1. **Record** what the original does, on hundreds of inputs.
2. **Port** it. You write the Rattle, or your coding agent does.
3. **Compare** the two, on the recorded inputs and on new ones.
4. **Prove** it. Rattle checks the proofs, which cover every input and not only the ones tried.

The port is done when its behavior matches, every proof checks, **and** the contract that they prove is the one you
read and agreed to. That last part matters: the easiest way for an agent to get a proof to pass is to prove less.

> [!NOTE]
> Anthropic made Rattle. This tool is a hobby project, built with Claude to explore what Rattle can do. It isn't
> made or endorsed by Anthropic.

## Try it

This needs [Rust](https://rustup.rs) and Python, but not Rattle. It works on Linux and macOS.

```sh
cargo install rattle-anything-cli
```

There is also [a script that downloads it](docs/install.md#without-rust), ready to run.

See which functions of your own code would port most easily, in a folder of Python, TypeScript/JavaScript, Rust, Go or C:

```sh
rattle-anything analyze .    # ranks them, and says where to start
```

Or follow one port from the start. Save this function as `clamp.py`:

```python
def clamp(x: int, low: int, high: int) -> int:
    if x < low:
        return low
    if x > high:
        return high
    return x
```

```sh
rattle-anything bridge clamp.py clamp --level total    # makes a Rattle project, rattle/clamp-rt
rattle-anything record rattle/clamp-rt                 # runs the Python on 200 inputs and keeps its answers
```

Write the port in `rattle/clamp-rt/src/lib.rt`. This one looks right:

```rust
#![targets("x86_64-linux")]

#[total]
pub fn clamp(x: i64, low: i64, high: i64) -> i64 {
    if x > high {
        high
    } else if x < low {
        low
    } else {
        x
    }
}
```

```sh
rattle-anything diff rattle/clamp-rt --runner preview
```

```text
184/200 recorded cases match
- clamp(7, 4611686018427387903, -1): expected 4611686018427387903, got -1
```

It tests the bounds in the other order, which shows when `low` is above `high`. Swap the two tests, and all 200 match.

`rattle-anything gate rattle/clamp-rt` then says what is left: you read the contract and lock it, and Rattle checks that the
port can't panic and always returns. Rattle needs x86-64 Linux: [set it up](docs/verify-with-rattle.md).

## Let your coding agent do it

```sh
rattle-anything setup
```

This tells Claude Code, Codex, Cursor, Gemini CLI and OpenCode how to use the tool. Restart yours, and ask it to port a
function to Rattle. [More on agents.](docs/agents.md)

Agreeing to the contract is up to you, and the agent gets no tool for it. One that can run commands could still do it
in your place, so [sign the contract](docs/contracts.md#a-lock-that-only-you-can-make) with a key that the agent can't use,
and the gate can tell.

## Why tests aren't enough

<p align="center">
  <img src="examples/media/gate.gif" width="792" alt="A port with a bug passes every test, and the gate refuses it because its proof fails. Without the bug, the gate passes.">
</p>

<p align="center">A bug that every test misses, <a href="examples/README.md#a-bug-that-no-test-finds">refused by the proof</a>.</p>

In the port of Go's `unicode/utf8`, one operator or number was changed at a time, 139 times, and 137 of those broke it. The
recorded cases missed 24 of them. The proofs refused all 137. [The same for the other
examples.](docs/status.md#bugs-planted-in-them)

You choose how much to prove, and can climb later:

| Level | Rattle proves, for every input |
| --- | --- |
| **L0 safe** | no undefined behavior |
| **L1 panic-free** | also no overflow, no bad index, no panic |
| **L2 total** | also that it always returns |
| **L3 correct** | also that the result is what the spec says |

## Read the promise, not the code

<p align="center">
  <img src="examples/media/primes.png" width="792" alt="Seven tries at counting primes faster. Four were kept, from 74 seconds down to 35 microseconds. Three were refused, one of which passes every test.">
</p>

An AI made this prime counter 2 million times as fast, and changed the code beyond recognition. The contract stayed the
same, so that is all you need to read. One version was made to cheat: it passes every test, and its proof fails.
[How `improve` judges a rewrite.](examples/README.md#code-that-rewrites-itself)

## Examples

Some of [what has been ported and proved](examples/README.md), for every input:

- [A ship that nobody can crash](examples/README.md#a-ship-that-nobody-can-crash), above, and
  [a swarm of them in a tunnel](examples/README.md#the-same-in-3d).
- [Leaves that never touch](examples/README.md#leaves-that-never-touch), at any moment and in any wind of a formula.
- [A QR code maker](examples/README.md#a-qr-code-maker), and a reader that still gets the text back when part of the code
  is torn out.
- [A museum of famous bugs](examples/README.md#a-museum-of-famous-bugs), such as Heartbleed, each refused by the proof.
- [Go's whole `unicode/utf8` library](examples/README.md#utf-8-from-gos-standard-library), and
  [an image format](examples/README.md#an-image-format) whose reader no file can crash.
- [The Game of Life at full speed](examples/README.md#life-at-full-speed), and
  [a compressor](examples/README.md#a-compressor-that-knows-the-rules) that gives back every recording exactly.

## Documentation

| To | Read |
| --- | --- |
| Install it, with or without Rust | [Install](docs/install.md) |
| Port a function, or a whole file of them | [Port a function](docs/porting.md) |
| Port a command-line tool | [Port a whole program](docs/whole-programs.md) |
| Check proofs with Rattle itself | [Verify with Rattle](docs/verify-with-rattle.md) |
| Know what a pass means, and what it doesn't | [What the gate checks](docs/gate.md) |
| Look up a command | [Commands and runners](docs/commands.md) |

[All docs](docs/README.md) has the rest: contracts, proofs written by an AI, CI, agents and languages.
`rattle-anything explain` has much of it in the terminal.

## What to know first

> [!WARNING]
> Rattle is a "research preview", and its README says that it is
> ["not maintained and not accepting contributions"](https://github.com/anthropics/rattle#readme). A bug in it may
> never be fixed. It isn't security audited either, and its authors say not to use it to verify untrusted code.
> Rattle Anything inherits every limit of Rattle's
> [threat model](https://github.com/anthropics/rattle/blob/main/rattle/docs/THREAT_MODEL.md).

- **It is new, and has only proved small code.** No program longer than about two hundred lines has been proved.
  [What has been run, and what hasn't.](docs/status.md)
- **Rattle makes programs only for x86-64 Linux**: not for phones, macOS or native Windows. Recording and previews work on
  macOS too.
- **A proof doesn't cover everything**, such as the stack or a mistake in Rattle's compiler.
  [What a pass doesn't cover.](docs/gate.md#what-a-pass-doesnt-cover)

[Security](SECURITY.md) says how to report a problem, and what each check of a download is worth.

## Thanks

It follows the shape of [rust-anything](https://github.com/erkamyaman/rust-anything) (record, port, diff, gate) and of
[REA](https://github.com/morluto/rea) and [Craft Anything](https://github.com/storytold/craft-anything) (one engine,
driven from a CLI, an MCP server or an agent skill), rebuilt around the thing that makes Rattle different: a port can be
proved.

## License

MIT or Apache-2.0, at your option, except two originals and the ports derived from them:

- `examples/originals/utf8.go` and `examples/ports/utf8-rt` are Copyright 2009 The Go Authors under Go's
  BSD-3-Clause license ([`examples/originals/LICENSE-go`](examples/originals/LICENSE-go)).
- `examples/originals/qoi.h` and `examples/ports/qoi-rt` are Copyright 2021 Dominic Szablewski under the MIT license at
  the top of [`qoi.h`](examples/originals/qoi.h).

Rattle is Copyright Anthropic PBC under Apache-2.0; this project is independent and not
affiliated with Anthropic. The downloads have the licenses of the libraries in them, in `notices/`.

QR Code is a registered trademark of DENSO WAVE INCORPORATED.
