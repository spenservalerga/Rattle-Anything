# Proofs: by an AI, for faster code, and between functions

[All docs](README.md)

`rattle-anything goals DIR` lists what Rattle can't prove yet, in seconds, and `rattle-anything explain proofs` collects what
answered the goals of the proved examples.

## Proofs that an AI writes

A port that gives the right answers is half of the work. For the other half, Rattle asks for proofs where it can't find
them by itself, and those are slow to write by hand. `prove` has an AI write them:

```sh
rattle-anything prove DIR --with "COMMAND" --rounds 5
```

The command runs in the port's folder and reads on stdin what is still open, the facts that it may use, and what became
of its last try. It writes in `proofs/`. After each round Rattle looks at the result. If it is worse than before, the best
state so far comes back. It ends when the whole gate passes, or when the rounds are used up.

You don't have to trust what it writes, since Rattle checks it. What matters is that it can't move the goal: the contract,
the specs, the lock, the recordings and the code go back to what they were after every round (`--code` lets it change the
code too, but not the contract in it). `prove` never locks a contract. That is still yours to read and lock. The command
runs with your rights, though, so pick one that you trust with that. Without `--with`, `prove` prints what the command would
read, for any AI or person to work from.

[`bench/prove`](../bench/prove#results) has 20 small ports to measure how well a given AI does. Claude Code tried the
first 16 and proved 14, for 15 to 156 cents each. The other two claims are false, by a mistake of mine that no test
shows, and it said why.

## Code that rewrites itself

![Seven tries at counting primes faster. Four were kept, from 74 seconds down to 35 microseconds. Three were refused, one of which passes every test](../examples/media/primes.png)

Once a port is proved, an AI can rewrite it as often as it likes, and nobody has to read the new code:

```sh
rattle-anything improve DIR --at '[1000000]'            # the proved port is version 1, timed on this input
# rewrite DIR/src and DIR/proofs, then:
rattle-anything improve DIR --note "Stop at the square root"
```

A rewrite is kept only if the whole gate passes, with Rattle's proofs and against the same locked contract, and it is
faster. If not, it goes to `versions/refused/` with the reason, and the last proved version comes back.
`--with "COMMAND" --rounds 10` has a command write each version, such as an AI on the command line. It runs in the port's
folder and reads on stdin what to do and what was tried. It runs with your rights, so pick one that you trust with that.

Rattle proves the answers. It doesn't prove the speed: `improve` measures that, on the one input that you give.
[See how the primes went.](../examples/README.md#code-that-rewrites-itself)

## Prove that two functions agree

```sh
rattle-anything equivalent DIR first second --domain u8 --show   # the theorem, without a build
rattle-anything equivalent DIR first second --domain u8          # Rattle proves it, or doesn't
```

This asks Rattle for a proof that two functions of the port give the same result for every input of the domain. The JSON
flag `proved` is about these two Rattle functions and nothing else.

**With `--originals`** it also runs both original programs and both compiled ports, for a project that you trust with two
units (add the second with `bridge --into`):

- Both signatures must have the chosen input and output type.
- It tries every `bool` or 8-bit input, and the same sample for all of them on larger domains.
- If any answers differ, the command fails, even when the theorem holds.

This tests the originals under the harnesses they are set up with. It doesn't prove that a compiler, a runtime or a
translation is correct. [The Python and Rust regression](../tests/relations/cross.sh) is an example that catches a changed
Python implementation.

## Prove a round trip

```sh
rattle-anything roundtrip DIR encode decode --show   # the theorem, without a build
rattle-anything roundtrip DIR encode decode          # Rattle proves it, or doesn't
```

In a workspace that you trust, this asks Rattle to prove that `decode(encode(input))` is `input`, and that it always
returns, for every value of the domain. That is `u8` unless you say otherwise. `--domain bytes` is for functions that borrow
a byte slice and return a byte vector.

- Both functions must be in `src/lib.rt`, and their preconditions, contracts and proofs must be enough for the theorem.
- The theorem is in a module of its own, `ra_relation`, so a type of the port's that is called `u8` or `Vec` can't stand
  in for Rust's.
- Rattle checks a throwaway copy of `src`, `specs`, `lemmas` and `proofs`, with a build rule that uses the standard library.
  The snapshot in the JSON identifies the sources that were copied, the theorem and the rule.

It is a theorem about the Rattle functions. It says nothing about an encoder that isn't ported or a program around them, it
doesn't approve a contract or replace the gate, and it doesn't prove the other direction: run that one too if both matter.

## Ready-made functions with proofs

`rattle-anything proof-library` prints four small total functions to use in a port: the complement of a byte, a copy of a
byte slice, addition modulo 256 and range checks.

`proof-library --install DIR` writes them to `src/ra_library.rt`, and refuses to overwrite a file. Add `mod ra_library;` to
`src/lib.rt` to use them. Rattle checks their proofs in your project. Review what changes in the contract before you approve
it again.
