# Examples

| Example | What it is | Proved? |
| --- | --- | --- |
| [Game of Life](#conways-game-of-life) | a port from Python, and a program that animates it | the port **yes**; the drawing **no** |
| [UTF-8](#utf-8-from-gos-standard-library) | four functions of Go's `unicode/utf8` | **yes** |
| [The larger of two bytes](ports/larger-rt) | the smallest port with a contract | **yes** |
| [Rattlesnake](#a-rattlesnake-path-traced) | a new program that follows rays of light | **no** |

**Proved** means that Rattle checked, for every input and not only the ones tried, that the code always
returns and that its result is what its [spec](ports/life-rt/specs/Lib.antt) says. `gate` also compares
each port with the original on hundreds of inputs. **Not proved** means that the program was built
with Rattle's compiler and nothing was checked about it.

All of this needs x86-64 Linux and `rattle-anything toolchain install`. Checking proofs needs
[Bazel](../docs/verify-with-rattle.md) too.

## Conway's Game of Life

![Gliders, a pulsar and a pentadecathlon in the Game of Life](media/life.gif)

```sh
rattle-anything run --release examples/life/main.rs      # plays in the terminal; Ctrl-C stops it
```

The original is 30 lines of Python, [`life.py`](originals/life.py): the rule, a cell's count of
neighbours, and one generation of the whole board. [`life-rt`](ports/life-rt/src/lib.rt) is its port,
with all three functions proved. [`life/main.rs`](life/main.rs) draws the boards that the port's `step`
returns. It uses the very file that Rattle proved, through the link [`life/life.rt`](life/life.rt), but
the drawing itself isn't proved, and neither is the program as a whole.

### What a small bug does

![The same board twice: the proved port stays in order, and a port with a bug falls apart](media/edge-bug.gif)

The port on the right forgets that a row ends, an easy slip when a board is one long list. Nothing
is wrong for 81 generations. Then a glider reaches the right edge, comes back on the left, and wrecks
the rest. `gate` refuses that port twice: recorded boards differ, and the proof fails.

### A bug that no test finds

![The gate passes every test and refuses the port, because its proof fails](media/gate.gif)

This bug only shows on a board of exactly 4099 columns. All 1,140 recorded and held-out inputs match
the Python, and the proof still refuses it, naming the line. To see the gate pass without the bug:

```sh
rattle-anything bridge --refresh examples/ports/life-rt      # writes this machine's paths
rattle-anything gate examples/ports/life-rt --runner rattle
```

The first proof on a machine also proves Rattle's standard library, which takes a while; after that it
takes seconds.

### What the proof took

A line for the loop's [invariant](ports/life-rt/proofs/Invariants.antt) and
[one lemma](ports/life-rt/proofs/Lib.antt) of two lines; Rattle's default tactic did the rest. On the
way it refused a helper whose `width - x` could have gone below zero, since nothing said that `x` was
inside the row. The contract says so now. `mutate --proofs` then planted 21 small bugs: 20 were
refused, by the cases and by the proof, and the last computes the same function (`<` for `<=`, where
both sides of the test give the same answer).

## UTF-8, from Go's standard library

![The gate passes for four functions of Go's unicode/utf8](media/utf8.png)

`ValidRune`, `RuneLen`, `RuneStart` and `AppendRune` of Go 1.24.7, against specs that say what UTF-8 is
and not how Go computes it. The [main README](../README.md#a-proved-example-from-gos-standard-library)
goes through it.

## A rattlesnake, path traced

![A coiled rattlesnake in a desert at sunset, with two cactuses and flat hills behind](media/snake.jpg)

```sh
rattle-anything run --release examples/snake/main.rs snake.png             # a quick picture
rattle-anything run --release examples/snake/main.rs snake.png 1280 200    # the one above, in minutes
```

[`snake/main.rs`](snake/main.rs) isn't a port: it is a new program, in one file and without
dependencies, and **nothing about it is proved**. It is here to show what plain Rattle can do: it builds
the snake from 1,400 spheres, follows 200 paths of light for each pixel, on all of the machine's cores,
and writes the PNG file itself.

A ray tracer can be proved, too. Rattle's own repository has
[one](https://github.com/anthropics/rattle/tree/main/rattle/examples/ray_tracer), proved correct against a
specification of how light travels.

## The pictures

[`media/make.py`](media/make.py) makes each one from real runs. The terminal text is what the command
printed. Long lines are cut, the colours are added, and the waits are shortened.
