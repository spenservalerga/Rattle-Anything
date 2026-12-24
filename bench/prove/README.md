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
- The tasks were chosen before anyone tried to prove them, and none was dropped for being too hard. I don't have proofs of
  them all, so 16 of 16 may be out of reach.
- They are common functions. Rattle's own library, which the AI may read, has relatives of some, such as `is_sorted` and
  `dedup`, but the proofs for these specs aren't anywhere that I know of.
- 16 tasks are few. One more or less is no real difference between two AIs.

## Results

Claude Code 2.1.358 with its default model, through `claude.py`, on 2026-12-24. So far on three of the 16, which were picked
beforehand as an easy, a middling and a hard one, by how many goals are open:

| Task | Goals open | Result | Rounds | Time | Cost at list prices |
|---|---|---|---|---|---|
| `count_above` | 2 | proved | 1 | 45 s | $0.26 |
| `index_of` | 7 | proved | 1 | 53 s | $0.49 |
| `sorted` | 20 | proved | 1 | 172 s | $1.56 |

Three tasks, each run once, don't give a rate. The other 13 haven't been run. What each round did is in
[`results/`](results). The proofs themselves aren't here, so that the next AI can't learn them.
