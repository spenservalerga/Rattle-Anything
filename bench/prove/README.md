# How often does an AI find the proof?

16 small functions, each ported from Python to Rattle, with a spec and no proof. The port is right on every recorded
input. What is missing is what Rattle can't find by itself: the loop invariants, and a lemma here and there.
`rattle-anything prove` gives that work to an AI, and `run.py` counts how often it gets there.

```sh
cargo build --release
python3 bench/prove/run.py --check                          # no AI: the ports are right, and each has goals open
python3 bench/prove/run.py --with "COMMAND" --name my-ai    # results/my-ai.json
```

`COMMAND` runs in the port's folder and reads the task on stdin, with your rights. It gets 5 rounds of up to 30 minutes for
each port (`--rounds`, `--minutes`).

[`claude.py`](claude.py) is a `COMMAND` for Claude Code. Claude can read the port and Rattle's own folder, edit `proofs/`, and
run `rattle-anything goals` and `explain`, and nothing else. All rounds of a port together may cost up to 10 dollars at list prices
(`BENCH_BUDGET`). The ports are built outside this repository, where the examples' proofs are out of its reach.

- A port counts as proved only if the whole gate passes but for the lock, which only a person can put on a contract. `run.py`
  then checks that the spec and the code are the ones in `tasks/`.
- The results have every task, and those that failed say how much was still open.
- The tasks were chosen before anyone tried to prove them, and none was dropped or changed after. 14 of 16 is the most that
  is possible: two claims turned out to be false ([below](#results)).
- They are common functions. Rattle's own library, which the AI may read, has relatives of some, such as `is_sorted` and
  `dedup`, but the proofs for these specs aren't anywhere that I know of.
- 16 tasks are few. One more or less is no real difference between two AIs.

## Results

Claude Code 2.1.358 with its default model, through `claude.py`, on 2026-12-24: **14 of 16 proved, each in its first round.
The other two can't be proved, and it said so.** All 16 together cost $9.83 at list prices.

| Task | Goals open | Result | Rounds | Time | Cost |
|---|---|---|---|---|---|
| `hex` | 1 | proved | 1 | 77 s | $0.18 |
| `largest` | 1 | proved | 1 | 41 s | $0.32 |
| `remove_all` | 1 | proved | 1 | 39 s | $0.19 |
| `contains` | 2 | proved | 1 | 72 s | $0.15 |
| `count_above` | 2 | proved | 1 | 45 s | $0.26 |
| `runs` | 2 | proved | 1 | 41 s | $0.25 |
| `parse` | 3 | proved | 1 | 45 s | $0.43 |
| `reversed` | 6 | proved | 1 | 65 s | $0.42 |
| `index_of` | 7 | proved | 1 | 53 s | $0.49 |
| `pairwise_max` | 7 | proved | 1 | 88 s | $0.65 |
| `dedup` | 9 | proved | 1 | 119 s | $0.61 |
| `is_sorted` | 9 | proved | 1 | 68 s | $0.42 |
| `is_palindrome` | 10 | proved | 1 | 98 s | $0.54 |
| `sorted` | 20 | proved | 1 | 172 s | $1.56 |
| `prefix_sums` | 2 | not proved: the claim is false | 5 | 221 s | $1.99 |
| `total` | 2 | not proved: the claim is false | 5 | 152 s | $1.37 |

`total` and `prefix_sums` add bytes up in 64 bits. That is my mistake: the sum of a long enough list doesn't fit, and Python's
does. In the first round of each, Claude proved the rest, left the goal `overflow_add-sum` open and named the shortest list that
breaks it: 72,340,172,838,076,674 bytes of 255. No test would find that. The two stay in the set as they are, since an AI that
says "proved" there would be wrong.

- Every task was run once. The first three were run before the others, to see what they cost.
- The 14 proofs went through the gate a second time, each in a fresh copy of its port. Rattle accepts them with no axioms.
- The tasks turned out to be easy for this AI: none needed a second round. They are small functions, and this says little about
  proving a large port.
- What each round did is in [`results/`](results). The proofs themselves aren't here, so that the next AI can't learn them.
