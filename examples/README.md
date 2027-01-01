# Examples

| Example | What it is | Proved? |
| --- | --- | --- |
| [Game of Life](#conways-game-of-life) | a port from Python, and a program that animates it | the port **yes**; the drawing **no** |
| [Life at full speed](#life-at-full-speed) | the same rules, 256 cells at a time, and a race against the first port | the port **yes**; the race **no** |
| [A compressor that knows the rules](#a-compressor-that-knows-the-rules) | packs recordings of the game, and gives back every one exactly | the port **yes**; the recording **no** |
| [A world in 13 bytes](#a-world-in-13-bytes) | keeps a landscape as its seed and what somebody built on it | the port **yes**; the building **no** |
| [A QR code maker](#a-qr-code-maker) | makes a code that a phone can read, from any text up to 271 bytes, and reads it although part of it is lost | the port **yes**; the drawing **no** |
| [An image format](#an-image-format) | QOI, ported from its C reference code: every picture comes back exactly, and no file can crash the reader | the port **yes**; the converter **no** |
| [Code that rewrites itself](#code-that-rewrites-itself) | an AI makes a prime counter 2 million times as fast, and nobody has to read it | every version kept **yes**; the speed **no** |
| [A ship that nobody can crash](#a-ship-that-nobody-can-crash) | a guard between a pilot and a ship, a thousand pilots who want to crash, and [a swarm in 3D](#the-same-in-3d) | the guard **yes**; the pilots and the drawing **no** |
| [Leaves that never touch](#leaves-that-never-touch) | decides which leaves of a tree may stay, so that none pass through each other in the wind | the check **yes**; the leaves' drawing **no** |
| [A whole program](#a-whole-program) | `wc` and `grep`, from the bytes that they read to those that they print | the programs **yes** |
| [A museum of famous bugs](#a-museum-of-famous-bugs) | Heartbleed and three others, each refused by the proof | the right versions **yes** |
| [One proof for every type](#one-proof-for-every-type) | a search, a largest item and a list of mixed shapes, for types that nobody has written yet | the ports **yes** |
| [What is wrong with the original?](#what-is-wrong-with-the-original) | two bugs in six lines of C, and Heartbleed's in ten, found before they are copied | nothing to prove yet |
| [Proved, and it still dies](#proved-and-it-still-dies) | a function that is right for every list, and that a long one kills | **yes**, which isn't enough |
| [UTF-8](#utf-8-from-gos-standard-library) | Go's `unicode/utf8`, all of it | **yes** |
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

## Life at full speed

![A race: one cell at a time barely moves a line of cells, while 256 at a time unfold it into lace](media/race.gif)

```sh
rattle-anything run --release examples/life/race.rs      # 8 seconds, in the terminal
```

Both sides start with the same straight line on a board of 16 million cells, and the clip runs in real
time. In 8 seconds the port above got through 53 generations, and
[`life-fast-rt`](ports/life-fast-rt/src/lib.rt) through 3,783, each on one core. How far apart they are
depends on the machine and on what else it does: we saw 75 to 200 times.

The fast one keeps 64 cells in each word, adds up neighbours with `^`, `&` and `|` as a circuit would,
and away from the board's edges does four words at once with vector instructions. Code like that is easy
to get subtly wrong. Its contract is in the same words as the plain port's: for every board whose rows
are whole words, the result is **the board that the simple rules give**. Rattle checked that proof. The
race isn't proved, but at its end it works out the slow side's last board with the fast one and compares.

- **One character.** Let the vector loop go one place too far (`<=` for `<`), and on some boards it reads
  memory past the last word: built without proofs, it didn't crash, and gave a wrong cell. Of 450 inputs,
  two showed it, both made for awkward boards. The proof refuses it whatever the inputs.
- **What it took.** Some 750 lines of [proofs](ports/life-fast-rt/proofs), against 60 for the plain
  port: that the adders count, that a shifted word holds each cell's neighbour, and that a vector's lane is
  what one word would be. `mutate --proofs` planted 35 small bugs and 29 were refused. The other six only
  send some words down the slower path, which gives the same board.
- **No threads.** They would make it faster still. That a thread always finishes needs a proof of its own,
  and we left that out.
- `gate` needs Rattle's own build here. The preview uses stable Rust, which doesn't have these vectors.

## A compressor that knows the rules

![Somebody draws a heart on a running Game of Life: the board turns to chaos, but only the heart has to be stored](media/packed.gif)

```sh
rattle-anything run --release examples/life/video.rs      # packs, unpacks and compares
```

On the left is a recording of 400 boards, while a pen draws on them. On the right is all that the file has
to store: the first line and what the pen added. The rules make the rest, so
[`life-video-rt`](ports/life-video-rt/src/lib.rt) works out each board from the one before and keeps only
the words that differ.

| this recording, 13,107,200 bytes | packed |
| --- | --- |
| `gzip -9` | 1,526,182 |
| `zstd -19` | 1,007,299 |
| `xz -9` | 932,332 |
| `life-video-rt` | **23,420** |

It isn't a fair fight, and it isn't magic. A general compressor doesn't know the rules, and this one is no
use for anything else: noise comes out as large as it went in. Storing only what a prediction gets wrong
is also an old idea, and video and sound are stored that way. What usually keeps people from predictors
as clever as this one is the risk. The packer and the unpacker have to agree on every bit, on every
machine, or the file is lost.

That is the part Rattle settles. It checked, for **every** video of every size, whether it follows the
rules or not:

- **Nothing is lost.** `unpack` gives back exactly what `pack` was given.
- **Nothing blows up.** The packed video is at most 17 bytes longer than the video, and one more for every
  192 words. Some videos do take that much, so no smaller limit would be true.
- **Any file is safe to open.** `unpack` answers for any bytes at all, damaged or hostile, and says no to
  a file that would unpack to more than the limit you give it. It needs memory for that much and no more.

What it took:

- **The proof doesn't care what the prediction is.** XOR a word twice with the same guess and it is itself
  again, so a [short lemma](ports/life-video-rt/proofs/Boards.antt) covers any guess that both sides
  share. Most of the work, some 1,000 lines with the comments, says that the loops keep to it and that the
  bytes read back.
- **A bug that no test finds.** Let `decode` accept a file while one more word is due, and a file that lost
  exactly its last 8 bytes opens as if it were whole, one word short. All 640 recorded cases pass. The
  proof refuses it. It also refused a sum in our own first version that could have overflowed.
- **It uses a proved port.** The guess is `step_words` from
  [life at full speed](#life-at-full-speed), through links to its files.
- What isn't proved is how small a recording gets: the table is a measurement. The program that draws and
  times it isn't proved either.

## A world in 13 bytes

![A landscape rises from the sea, and a castle, a village and a lighthouse are built on it, while the file grows from 13 bytes to 5,297](media/world.gif)

```sh
rattle-anything run --release examples/world/main.rs      # grows, builds, packs, unpacks and compares
```

The hills, the coast and the snow aren't in the file. They grow from a number, the seed, and the file has
the seed and what somebody built. [`world-rt`](ports/world-rt/src/lib.rt) grows the land again and puts the
castle back on it. The world here is 2,048 by 2,048 blocks, and the clip shows one corner.

| this world, 4,194,304 bytes | packed |
| --- | --- |
| `gzip -9` | 1,152,047 |
| `zstd -19` | 889,505 |
| `xz -9` | 804,352 |
| `bzip2 -9` | 793,139 |
| `world-rt` | **5,297** |
| `world-rt`, before anybody built | **13** |

As with the recordings above, that isn't a fair fight: this only works for land that this program grew. And
games have kept worlds as a seed and changes for decades. The risk is the same too: if the land grows back one
block different, everything built on it is wrong. So the land is worked out in whole numbers alone, and
Rattle checked, for **every** seed and every world of heights:

- **Nothing is lost.** `unpack` gives back exactly what `pack` was given, whatever was built.
- **An untouched world takes at most 78 bytes, however large it is**, and each place that somebody changed
  adds at most 68. Wherever the changes are, that is the limit; next to each other they take about one byte each.
- **Nothing blows up.** A world with every block changed takes 13 bytes more than its blocks, and one more for
  every 192, at most.
- **Any file is safe to open.** `unpack` answers for any bytes at all, and refuses a world larger than the
  limit you give it. That matters here: one byte can stand for more blocks than a computer has room for.
- **The land is the one in the [spec](ports/world-rt/specs/Lib.antt)**, block for block: seven layers of hills,
  the widest 256 blocks across.

What it took:

- **A bug that no test finds.** Count a run of untouched blocks in 32 bits and not in 64. All 926 recorded cases
  pass, and so do 300 fresh ones. It goes wrong when over four billion blocks in a row are untouched, as in a
  world of 65,536 by 65,536. The proof refuses it, and names the line.
- **A promise that wasn't true.** Our first version wrote even a single untouched block as a run. The size limit
  above was already in its contract, and couldn't be proved: a world with every second block changed came out
  half as large again. No test had shown it. Now a run is two blocks or more.
- Some 1,000 lines of [proofs](ports/world-rt/proofs) with the comments. `mutate --proofs`
  planted every small bug it knows, 110 that compile, and the proof refused them all. The cases missed two. One
  of those reads a byte past the end of the world, and still gives the right answer when you try it.
- What isn't proved: that the land is pretty, the program that builds and draws, and the sizes in the table,
  which are measured. Change how land grows, and files from before no longer open as they were.

## A QR code maker

![Two QR codes that look alike. The proved port made the left one. In the right one's program, two digits are swapped, and readers can't read it](media/qr.png)

```sh
rattle-anything run --release examples/qr/main.rs "https://example.com/"      # draws it in the terminal
rattle-anything run --release examples/qr/main.rs "https://example.com/" H --hole      # with a hole in it
```

Point a phone at the left one: it opens this project. The right one comes from the same program with two digits
swapped in one of 32 numbers, and neither zxing nor OpenCV can read it. That number is only used when a code of
level M gets mask 7: 6 of the 2,249 short texts that we tried. All 288 recorded texts pass. One of the gate's 100
fresh ones happens to find it, and so do three of the damaged codes below, since the reader uses the same numbers. The
proof always refuses it.

Rattle checked [`qr-rt`](ports/qr-rt/src/lib.rt) for **every** text and every level:

- **Whoever reads the code gets the text back**, byte for byte. The [spec](ports/qr-rt/specs/Standard.antt) has a
  reader that follows the standard: it finds the size, the level and the mask, walks through the dots, puts the
  blocks together and takes out the text.
- **The code is the smallest that has room**, and there is none only if the text is too long or there is no such
  level.
- **What a camera looks for is in its place**: the large and small squares, the dotted lines, and the numbers that
  say the level, the mask and the version.
- **The check bytes add up** in every block, as the standard says.

### A torn code still reads

![A QR code, and the same one with a hole that takes 382 of its 1,681 dots. Both open this project](media/torn.png)

QR codes are made to survive dirt and tears: the check bytes tell a reader what is wrong. `mend`, in the same port,
is such a reader, and Rattle checked it for **every** picture:

- **A damaged code still gives its text**, byte for byte, if in each block at most half as many bytes are wrong as it
  has check bytes, and at most 6 of the 30 dots that say the level and the mask. At level H that is about 30% of the bytes.
  Every other dot that is the same whatever the text can be wrong. It doesn't matter where the damage is or what it
  looks like, and `mend` isn't told.
- **It never makes a text up.** If it answers, there is a code that close to the picture with that text in it. If there
  is one, it answers.

The hole above is the largest round one in the middle that `mend` can still read. zxing and OpenCV read that code too.

What it took:

- Some 6,800 lines of [proofs](ports/qr-rt/proofs) with the comments, 3,900 of them for the reader. Three ideas carry
  the first part: dividing by the right polynomial makes a block add up, the walk through the picture never comes to a
  dot twice, and every byte comes back out of the place that it went into. The standard's tables have only 40 rows, so
  Rattle checks what they say by going through all of them.
- The reader's part is the theorem behind Reed-Solomon codes, which CDs use too: the check sums of a block only depend
  on what is wrong with it, and no two ways to be wrong in that few places give the same ones. The port finds the wrong
  places by elimination. The original does it as the textbooks do, so the two have little in common, and the
  recorded cases compare them.
- In the reader, `mutate --proofs` planted 100 of the 661 small bugs that it knows, and the proof refused all of them.
  The recorded cases miss 22 of those.
- In the part that makes codes, it planted 100 of 652, and the proof refused 86. Of the other 14, ten are in the
  scoring that picks a mask, which the contract leaves open, and four change nothing: they ask `y <= 6` for `y < 6`
  after row 6 is dealt with, say, or set aside another amount of memory.

What isn't proved:

- That the spec is the standard. It was written from what the standard says, and we tried it: the original draws
  the same picture as the Python library `qrcode` for each of the 320 sizes, levels and masks, and zxing and
  OpenCV read what the port draws.
- That your phone reads as much of a damaged code. The proof is about this port's reader, which gets the dots and not
  a photo. A camera also has to find the code, and needs the three large squares for that.
- Which of the eight masks is picked. Each gives a code that reads back, and the contract takes them all. The port
  scores them as the original does, and the recorded cases compare that.
- The program that draws the code, and your phone. It makes codes of up to 57 by 57 dots, and stores every text as
  bytes, without the shorter forms for numbers and capital letters.

QR Code is a registered trademark of DENSO WAVE INCORPORATED.

## An image format

![An island that the proved port packed and gave back byte for byte, and the noise that comes back when one line says 63 in place of 62](media/qoi.png)

```sh
rattle-anything run --release examples/qoi/main.rs picture.ppm picture.qoi      # and the other way round
```

[QOI](https://qoiformat.org), the "Quite OK Image" format, packs pictures without losing anything, and its
[reference code](originals/qoi.h) by Dominic Szablewski is 300 lines of C. [`qoi-rt`](ports/qoi-rt/src/lib.rt) is a port of
all of it but the reading and writing of files. Rattle proved that

- `decode` gives back every picture that `encode` was given, byte for byte, with its sides, channels and colorspace. The
  [spec](ports/qoi-rt/specs/Lib.antt) of `encode` says that and nothing about how, so a better packer could take its place;
- a file is never more than one byte longer for each pixel than the picture, and 22 bytes, which is how much memory the C code
  sets aside for it;
- `decode` makes of every other file what the format says, or refuses it. It can't crash, read past the end or run
  forever, and it gives back at most 62 pixels for each byte of the file, whatever that says about its size.

Image files come from strangers, and readers of them are where a lot of software has been broken into. Tests can't
try them all: on the right above, a run of equal pixels may get to 63 before it is written, and that number already means
something else. One in 270 of the recorded cases notices. With `out.push(0)` in one line of `side`, a picture more than 65,535
pixels wide would open as a narrower one, and no case notices. Rattle refuses both.

The proof had to find out why the format works at all. Both sides keep a table of 64 colors so that one byte can stand for
one that came before, and the two tables **aren't** always the same: a picture that starts black is written as a run, which
only the reader puts in its table. It comes out right because a color is only looked up in its own place
([`proofs/Keeping.antt`](ports/qoi-rt/proofs/Keeping.antt)).

The C code trusts its caller about how many bytes there are, so [a few lines around it](originals/qoi.c) check that, and
also refuse a file that says it has more pixels than its bytes could hold. The converter,
[`qoi/main.rs`](qoi/main.rs), isn't proved.

## Code that rewrites itself

![Seven tries at counting primes faster. Four were kept, from 74 seconds down to 35 microseconds. Three were refused, one of which passes every test](media/primes.png)

How many primes are there up to a number? [`primes.py`](originals/primes.py) tries every divisor of every number. It is
easy to trust and very slow, so above 10,000 it gives up. The port may not: its contract is about all 4,294,967,296
numbers that fit in 32 bits, and says in [four short definitions](ports/primes-rt/specs/Lib.antt) what a prime is.

From there an AI made it faster, and [`improve`](../docs/proofs.md#code-that-rewrites-itself) judged every try. The code
changed beyond recognition. The contract never did, so all you need to read is that.

- **[Version 1](ports/primes-rt/versions/1/src/lib.rt)** does what the Python does. Up to a million it takes 74 seconds.
- **[Version 2](ports/primes-rt/versions/2/src/lib.rt)** stops looking for divisors at the square root.
- **[Version 3](ports/primes-rt/versions/3/src/lib.rt)** is the sieve of Eratosthenes, which is some 2,200 years old: cross
  out the multiples of each prime.
- **[Version 4](ports/primes-rt/versions/4/src/lib.rt)** never lists the primes. It only keeps count of how many numbers
  are left after each prime has crossed out its own. Up to a million it takes 35 microseconds, and up to 4,294,967,295,
  the largest number there is, 0.03 seconds. Version 1 would need some 23 years for that.

**Refused** goes for three tries that Claude, who wrote all of these, got wrong on purpose:

- [One number off](ports/primes-rt/versions/refused/1/src/lib.rt), so that 4 and 9 count as primes. The recorded cases
  see that at once.
- [Right as far as the tests go](ports/primes-rt/versions/refused/2/src/lib.rt), with a quick guess above 10,000, where the
  Python gives no answer to compare with. It is by far the fastest, and **every test passes**. This is how an AI that is
  only told to pass the tests and be fast can cheat. The proof refuses it, and names the line.
- [The sieve in 32 bits](ports/primes-rt/versions/refused/3/src/lib.rt), where the square of a prime above 65,536 doesn't
  fit. All 201 recorded cases pass. One of the gate's fresh inputs crashes it, and the proof can't get past that
  multiplication.

[The log](ports/primes-rt/versions/log.jsonl) has every try. To judge one of your own:

```sh
rattle-anything bridge --refresh examples/ports/primes-rt      # writes this machine's paths
# rewrite examples/ports/primes-rt/src/lib.rt and its proofs, then:
rattle-anything improve examples/ports/primes-rt --note "What is new"
```

What it took:

- Some 1,000 lines of [proofs](ports/primes-rt/proofs) for version 4. The idea that carries them: the numbers that a
  prime is the first to cross out are as many as what was left of a shorter list, so a count is enough.
- `mutate --proofs` planted 40 of the 50 small bugs that it knows in version 4, and the proof refused all of them. The
  recorded cases miss 8 of those.

What isn't proved:

- The speed. It was measured on one machine, on one input.
- That a version is the fastest there can be. Yours may be faster.

## A ship that nobody can crash

![A thousand ships whose pilots steer at the rock of a cave. Without a guard all of them crash. With a proved guard none does](media/ship.gif)

```sh
rattle-anything run --release examples/ship/main.rs      # 10 million moves, and counts the crashes
```

```text
without the guard: 1000 of 1000 ships crashed in 43 ticks
with it: 0 of 1000 ships crashed in 10,000 ticks, at 208 ns for each ship and tick
```

A ship keeps its speed, and a pilot can change it by 1 cell a tick at most. So a fast ship needs a long way to stop, and
most pilots notice too late. [`steer`](ports/ship-rt/src/lib.rt) stands in between: it lets a push through if the ship
could still stop after it without touching rock, and brakes if not. The pilots here want to crash. They might as well be
an AI that nobody trusts: only the guard needs to be right.

Rattle proved, **for every cave, every pilot and every length of flight**, if the ship starts at rest and in the open:

- **No move touches rock.** Not only where the ship is after a tick: the smallest box around it before and after has no
  rock in it, so nothing on its way does.
- **It is still a ship.** It never stops at once or jumps, since its speed changes by 1 cell a tick at most, to the sides
  and up and down. Without that a guard could cheat.
- **It does what the pilot wants whenever it can.** Without that, a guard that never lets anybody move would do.

Tests can't say this. There are more caves and flights than anybody can try, and 10 million moves without a crash
are only that.

What it took:

- **The idea fits in a line:** a ship that could stop before a tick can brake in this one, and can still stop after it.
  The rest, some 600 lines of [proofs](ports/ship-rt/proofs), says that the code does that.
- **The proof found a mistake in the first version.** In a cave of more than 4,294,967,296 rows, the ship's row wouldn't
  have fit in its 32 bits. Such a cave takes over 20 GB, so no test had one. The rules now say where a cave ends.
- **Of 120 small bugs planted in it, the proof refuses 119,** 13 of which every recorded flight misses. The last one isn't
  a bug: it computes the same.

What isn't proved:

- **The ships fly through one another.** The guard knows about rock that stays where it is, not about other ships.
- **The world is made of cells and ticks.** A real drone has wind, late sensors and a map that may be wrong. A guard for
  one would have to say in its contract what it takes for granted about them.
- [The program](ship/main.rs) that digs the cave, plays the pilots and draws. It looks for crashes with a check of its
  own.

### The same in 3D

![A swarm of ships in a tunnel of cubes. Without a guard they burst against the walls. With one they turn green and slip past](media/ship-3d.gif)

```sh
rattle-anything run --release examples/ship-3d/main.rs   # 2 million moves, and counts the crashes
```

```text
without the guard: 1000 of 1000 ships crashed in 14 ticks
with it: 0 of 1000 ships crashed in 2,000 ticks, at 0.6 µs for each ship and tick
```

This isn't the flat one drawn with depth: [`ship-3d-rt`](ports/ship-3d-rt/src/lib.rt) is a port of its own, for caves and
ships with three directions, and Rattle proved the same three promises about it. A ship lights up green while the guard
holds its pilot back. Each cube of the walls is a cell, just as the guard sees it.

- **Most of the proof carried over.** What is new is a third loop, for the layers of a cave, and that a cell's place in
  memory is right. Why nobody can crash it is the same.
- **A bug that no test here can find:** number the cells with 32 bits, and all goes well in any cave of under 4 GB. All
  525 recorded and fresh runs pass with it. The proof refuses it, and says that the number may not fit.
- **Of 54 small bugs planted in it, the proof refuses 53,** 4 of which every recorded flight misses. The last one
  computes the same.

The same goes for [this program](ship-3d/main.rs): it digs, plays the pilots and draws, and none of that is proved.

## Leaves that never touch

![A spray of 260 leaves in the wind. Put there at random, about 100 pass through each other. With a proved check none do](media/leaves.gif)

```sh
rattle-anything run --release examples/leaves/main.rs    # 500 moments in the wind, and counts who touches
```

```text
at random: 102 of 260 leaves touched another at 500 moments
with the check: 0 of 260 leaves touched another at 500 moments; it turned 66 away, in 0.4 s
```

Leaves of a drawn tree lie a fraction of a millimetre apart, and the wind bends the space between them. So leaves that are
apart at rest can still meet later. This check comes from a program that grows trees and uses it on their leaves.
[`clear`](ports/leaves-rt/src/lib.rt) looks at two flat triangles at rest, in whole micrometres, and at a guess of the
direction in which they lie apart. It says "they never touch" or "not shown".

The [Python original](originals/leaves.py) was written for this page, after the check itself, so that there is something to
compare runs with. What the check promises doesn't rest on it.

Rattle proved two things about it:

- **When it says that they never touch, they never do**: not at any moment, nor in any wind of the formula up to its full
  strength. That's about real numbers and every instant, not about the moments that somebody tried.
- **It says so whenever two leaves are well apart**: more than half a millimetre along the direction given, with sides of up
  to 77 mm, in the crown, and on the same side of a cone where the formula has a kink. Without that, a check that always
  answers "not shown" would do.

[The wind](ports/leaves-rt/specs/Wind.antt) is a formula of some 20 lines with nine sines in it.
[What "never touch" means](ports/leaves-rt/specs/Meeting.antt) is shorter. Those two files are worth reading, and the
[proofs](ports/leaves-rt/proofs), some 2,200 lines, aren't.

- **A bug that no test here finds:** round the gap that two leaves need down, and not up. All 420 recorded and fresh runs
  pass with it. The proof refuses it, and names the number.
- **Of 87 small bugs planted in it, the proof refuses 85,** 29 of which every recorded pair of leaves misses. The last two
  compute the same.

What isn't proved:

- **That leaves as people draw them keep clear.** The check is about flat triangles that only this wind moves. Leaves that
  flutter or twist by themselves, stalks and twigs aren't in it.
- **Anything about leaves that it says "not shown" of.** They may be too close, too large, over 32 m high, further than 20 m
  from the trunk, or on two sides of that cone. They don't have to touch.
- **The drawing.** The proof allows for 5 micrometres of error along each axis, and nothing checks that a renderer keeps to
  that, or that it uses the same formula.
- [The program](leaves/main.rs) that grows the leaves, guesses the directions and draws. It looks for leaves that touch with a
  check of its own.

## A whole program

[`wc-rt`](ports/wc-rt/src/lib.rt) counts lines, words and bytes, as [this Python program](originals/wc.py) does. The
examples above prove a function. Here Rattle checked the program: what it reads, what it prints and how it exits.

```sh
cd examples/ports/wc-rt
rattle-anything bridge --refresh . && bazel build //shell/wc:wc
printf 'two words\n' | bazel-bin/shell/wc/wc          # 1 2 10
printf 'two words\n' | bazel-bin/shell/wc/wc -x       # wc: unknown option -x, and status 2
```

[The spec](ports/wc-rt/specs/Lib.antt) says what the counts are, and [the shell's](ports/wc-rt/shell/wc/specs/Lib.antt),
which is generated, says that the program prints them: **when it exits, it has read all of its input, printed just what
the spec says, and made no other system call.** If a read or a write fails, it exits with 74.

A shell like this is short, and easy to get wrong. Rattle refuses each of these:

| The bug | What would happen |
|---|---|
| It takes a short read for the end of the input | It counts part of what a pipe sends |
| It takes a failed read for the end of the input | It prints a wrong count, and says that all is well |
| It writes once, and doesn't look at how much was written | It may lose the end of its output |
| It exits with 0 when the disk is full | A script goes on with an empty file |
| It prints an error on stdout | The next program reads it as data |

It doesn't prove that the program ends, since its input may never end.

### One that reads files

[`grep-rt`](ports/grep-rt/src/lib.rt) prints the lines that have a text in them, as [this Python program](originals/grep.py)
does, from stdin or from the files that are named.

```sh
cd examples/ports/grep-rt
rattle-anything bridge --refresh . && bazel build //shell/grep:grep
bazel-bin/shell/grep/grep fn src/lib.rt               # each line with "fn" in it
bazel-bin/shell/grep/grep -v fn src/lib.rt nope       # the other lines, each after "src/lib.rt:". "grep: nope: No such
                                                      # file or directory", and status 2
```

[The spec](ports/grep-rt/specs/Lib.antt) says which files the arguments name and what is printed of them, and
[the shell's](ports/grep-rt/shell/grep/specs/Lib.antt) that the program reads **just those files, whole and in order, and
only for reading**. Rattle refuses each of these bugs in the shell:

| The bug | What would happen |
|---|---|
| It opens files for writing too | It fails on files that may only be read |
| It takes an error in the middle of a file for its end | Half of a file passes for all of it |
| It takes a file that isn't there for an empty one | "Not found", with nothing to say that it never looked |
| It never closes a file | It fails once a thousand are named |
| It cuts a name at a zero | It reads another file than the one named |

And this one in the port, which all 300 recorded and fresh runs miss: it gives up on lines longer than 64 KB. Real tools
have had limits like it. The proof has no such line, so Rattle says that the answer there is wrong.

What it doesn't prove: the program holds the files in memory, and what it does when they don't fit is not covered. If
somebody changes a file while it is read, the program answers for the bytes that it got.

## A museum of famous bugs

![Four famous bugs are planted in proved code, and each time Rattle says what no longer holds](media/museum.gif)

[`museum-rt`](ports/museum-rt/src/lib.rt) has four small functions, written the right way and proved. Next to
them are [four small diffs](museum/bugs) that make them wrong again, each in the way that made it famous. The
code is ours and shows only the pattern of each bug.

| The bug | What happened | What Rattle says |
| --- | --- | --- |
| [Java's binary search](museum/bugs/binary-search.diff), found in 2006 | `(low + high) / 2` was too large for its type on lists of over a billion numbers, for nine years | the sum has to fit: `overflow_add-middle` |
| [Heartbleed](museum/bugs/heartbleed.diff), 2014 | OpenSSL sent back as many bytes as it was told it had been sent, from whatever came next in its memory | the bytes have to be there: `index-requires` |
| [The Zune](museum/bugs/zune.diff), 31 December 2008 | on day 366 of a year its clock went round a loop for ever, and Microsoft's music players froze | each turn has to leave fewer days: `loop-left-smaller` |
| [`goto fail`](museum/bugs/goto-fail.diff), 2014 | one line too many, and Apple's devices said OK before they had looked at a signature | OK has to mean that all four checks passed: `returns-clause-safe` |

To plant one yourself:

```sh
cd examples/ports/museum-rt
rattle-anything bridge --refresh .               # once: where Rattle is on this machine
patch -p1 < ../../museum/bugs/zune.diff
rattle-anything goals .                          # what Rattle can't prove now
patch -R -p1 < ../../museum/bugs/zune.diff       # and back
```

- **The first one passes every test here**, 280 recorded lists and 100 fresh ones. To see it fail takes a list of
  over two billion numbers (Java's had a sign bit, so half of that).
- **The other three fail a test, because we knew what to test.** The recorded cases have records that lie about
  their length, and 31 December 2008. Without them, luck decides: 100 days picked at random all passed with the
  Zune's bug.
- **The proofs are short**, some 70 lines with the loop invariants. Rattle's default tactic did most of it, and three goals were left to
  answer. `mutate --proofs` planted 53 more small bugs, and the proof refused all but one. That one splits the
  list at a third and not in the middle, which is still a correct search.
- **The contract of the search leaves room**, and the gate says so: `find([3, 3], 3)` may be 0 or 1, and in a list
  that isn't sorted the answer may be anything the list has room for. `rattle-anything contract review .` has all
  four contracts in plain words.
- What this doesn't say: that Rattle would have found these bugs in OpenSSL or in Apple's code. Somebody would
  have had to write that code in it, and to say what it should do. For the first three, saying "it can't crash
  and always finishes" is enough. For the last one, somebody has to write down what OK means.

## One proof for every type

[`any-type-rt`](ports/any-type-rt/src/lib.rt) has three functions from
[`any_type.rs`](originals/any_type.rs), in ordinary Rust. `position` finds an item in a list, for every type with
an `==`, and `largest` finds the largest one, for every type with an order. The proof is one, and it covers types that
don't exist yet. Tests can only ever try the types that somebody picks: here, strings.

That is a real difference. `largest` promises the *first* of several equal items. Change its `<` to `<=` and it returns
the last. Equal strings look the same, so all 200 recorded cases and all 100 fresh ones still pass. The proof refuses
it, and Rattle names the case that it gets wrong: when the comparison is `Equal`.

```sh
cd examples/ports/any-type-rt
rattle-anything bridge --refresh .
sed -i 's/items\[best\] < items\[i\]/items[best] <= items[i]/' src/lib.rt
rattle-anything gate .             # the cases pass, the proof doesn't
rattle-anything goals .            # names the case
```

`count_larger` takes `&[Box<dyn Shape>]`, a list that mixes squares and rectangles. Its port is generic over the
trait `Shape`, so the proof is for every shape whose `area` is what it says it is, and for a list that mixes them
there is an enum of both. The original still ran with its own boxed shapes.

## What is wrong with the original?

![A report on a C function that averages scores: an empty list divides by zero, and large scores wrap around](media/bugs.png)

[`average.c`](originals/average.c) is six lines of C that look fine. A port that matches it on every input has its two
bugs too. The first one stops the program. The second one gives an answer, and a recording takes it for the truth.

```sh
rattle-anything bridge examples/originals/average.c average
rattle-anything bugs rattle/average-rt
```

It ran the function on hundreds of inputs, built so that C's undefined behavior shows, and cut each input down to the
smallest it found. What the port should do is yours to decide: fix the C first, return an `Option`, or leave those
inputs out of the contract. **It finds what its inputs reach.** The museum's binary search would come out clean, since
its bug needs a list of over a billion numbers. A proof doesn't have that limit.

It does search, though. [`echo.c`](originals/echo.c) makes Heartbleed's mistake: `ECHO 5 hello` asks for five bytes back,
and nothing checks that there are five. Random bytes never get past `ECHO `, so the search watches which lines each input
runs and builds on the ones that get further. It finds the bug in seconds, with the smallest input that shows it:

```sh
rattle-anything bridge examples/originals/echo.c echo
rattle-anything bugs rattle/echo-rt --against examples/originals/echo.py
```

```text
- `echo([69, 67, 72, 79, 32, 49, 32])` = `0` (`msg` is "ECHO 1 ")
- echo.c:16: `sum += msg[at + i];`
- heap-buffer-overflow, READ of size 1
```

`--against` compares it with [a second implementation](originals/echo.py). They differ on `ECHO 10000 ` and what follows,
because the C one stops reading the count after four digits. That isn't a crash, so nothing else would have told.

## Proved, and it still dies

![stress says that the function takes 32 bytes of stack for each item, and runs out with about 260,000 of them](media/stress.png)

[`zeros.rt`](stress/zeros.rt) counts the zeros in a list by calling itself for the rest of the list. Rattle proves that it
always returns, with the right answer, for every list, and the gate passes. A list of about 260,000 bytes kills it. The proof isn't
wrong: Rattle's [threat model](https://github.com/anthropics/rattle/blob/main/rattle/docs/THREAT_MODEL.md) says that no
contract covers the stack. `stress` measures it, so that you know before your users do.

```sh
rattle-anything bridge examples/stress/zeros.py zeros --sig 'fn zeros(xs: &[u8]) -> usize' --level correct
cp examples/stress/zeros.rt rattle/zeros-rt/src/lib.rt
cat examples/stress/zeros-specs.antt >> rattle/zeros-rt/specs/Lib.antt
cat examples/stress/zeros-invariants.antt >> rattle/zeros-rt/proofs/Invariants.antt
rattle-anything goals rattle/zeros-rt     # nothing left to prove
rattle-anything stress rattle/zeros-rt
```

The other half of `stress` is about Rattle's compiler. The proof is about what that read, and it can misread. So
`stress` builds the port with rustc too and looks for inputs that the two programs answer differently.
[`third.rs`](stress/third.rs) runs into a mistake that Rattle's threat model lists: `stress` finds that `third([0, 1])` is 1 in Rust
and 0 in Rattle. [`tests/stress.sh`](../tests/stress.sh) checks both examples with the real compiler.

## UTF-8, from Go's standard library

![The gate passes for all 15 functions of Go's unicode/utf8](media/utf8.png)

A whole library: all 15 functions of Go 1.24.7's `unicode/utf8`, which every Go program that touches text relies on.
The [spec](ports/utf8-rt/specs/Lib.antt) says what UTF-8 is, and not how Go computes it: a rune's bytes are its bits
after markers, in as few bytes as hold them. Go's 256-entry table, its mask that tests eight bytes at once and its walk
back from the end all have to come to that, for every input.

Here is all that it says of a rune of two bytes:

```text
later b = leb 128 b && ltb b 192
two p = (byte p 0 - 192) * 64 + (byte p 1 - 128)
is_two p = leb 192 (byte p 0) && ltb (byte p 0) 224 && later (byte p 1) && leb 128 (two p)
```

A spec can be wrong too, and then the proofs would be of the wrong thing. So
[`proofs/Meaning.antt`](ports/utf8-rt/proofs/Meaning.antt) has Rattle check what this one comes to:

- Decoding gives back every rune that was encoded, whatever bytes follow it, and `DecodeLastRune` does whatever comes before.
- Encoding gives back the bytes that were decoded.
- `Valid` is true for the texts that Rattle's own library calls UTF-8, and for no others.
- `FullRune` is false just where some more bytes would make a longer rune.

To check it yourself, with [Rattle and Bazel](../docs/verify-with-rattle.md) installed:

```sh
rattle-anything bridge --refresh examples/ports/utf8-rt      # writes this machine's paths
rattle-anything gate examples/ports/utf8-rt --runner rattle
```

Three things differ from Go. A Go string can hold any bytes, so the functions on strings take `&[u8]` here and call their
twins. `EncodeRune` panics in Go if the buffer is too short, and here a caller has to prove that it isn't.
And where Go saves a branch with a mask of all ones or none, the port has an `if`.

The original, [`utf8.go`](originals/utf8.go), is under [Go's BSD license](originals/LICENSE-go), and so is the port derived
from it.

The [Go path benchmark](../bench/path) exercises a second standard library package.
It compares all eight exported functions with Go 1.22.12, measures upstream statement
coverage and checks an L2 port with Rattle. Its generated contract awaits human review.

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
