# How often does an AI find the proof?

20 small functions, each ported from Python to Rattle, with a spec and no proof. The port is right on every recorded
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
- The tasks were chosen before anyone tried to prove them, and none was dropped or changed after. For the original set, 14 of 16 is the most that
  is possible: two claims turned out to be false ([below](#results)).
- They are common functions. Rattle's own library, which the AI may read, has relatives of some, such as `is_sorted` and
  `dedup`, but the proofs for these specs aren't anywhere that I know of.
- The original 16 tasks are few. One more or less is no real difference between two AIs.

## Comparing local models

The original 16 tasks are unchanged. Four more test stable partitioning, a backward
search against a forward spec, counting runs, and a rolling sum modulo 256. The last
one is defined for all lengths, unlike the two original unbounded sums.
Run `python3 bench/prove/test_matrix.py` to test the coordinator without a writer.

`local.py` uses `llama-completion` in offline mode with a local Qwen2.5-Coder
Instruct GGUF file. It gives the model the port, its spec, a small example and
up to 1,400 characters of open goals. Only the proposed text for
`proofs/Invariants.antt` is used. It cannot invoke tools or choose file paths.
This measures a single invariant proposal, a different task from the interactive
Claude Code experiment below.

Install llama.cpp with `llama-completion` on PATH. With both model files
already on local disk, run the following from the root of the checkout.
Set `MODELS` to their absolute directory and use paths without spaces.

```sh
python3 bench/prove/run.py partition last_index run_count rolling_byte \
  --model "qwen-coder-0.5b=python3 $PWD/bench/prove/local.py $MODELS/qwen2.5-coder-0.5b-instruct-q4_k_m.gguf" \
  --model "qwen-coder-1.5b=python3 $PWD/bench/prove/local.py $MODELS/qwen2.5-coder-1.5b-instruct-q4_k_m.gguf" \
  --slots 1 --rounds 1 --minutes 10 --results ./local-results
```

This prints a plan. Add `--execute` to run it. Other `LABEL=COMMAND` entries
can use any trusted writer that reads the task on stdin. The commands run with
your permissions and can charge for usage if they use a paid service. The two
commands above only use local weights. Use a new results directory for each
comparison. Each writer gets a separate working directory. Each Bazel slot
can use more than a gigabyte.

All models see the same tasks, CLI binary, round limit and time limit. The
coordinator stores a report per label and a `comparison.json` with results by
task, elapsed seconds, rounds and cost. A missing price is recorded as null.
Elapsed time includes builds, so shared caches can benefit later models.
`failed` means a run error, and `open` means a proof stayed incomplete.
A failed run leaves an entry in the denominator and makes the command exit 1.
Only `prove` can report success. The coordinator also checks that the original,
code and spec stayed intact and rejects success on either known false claim.

## Local CPU pilot

Both models attempted each new task once, with a 256-token generation limit,
greedy sampling, a 4,096-token context and two inference threads. The runner used
the Linux v0.10.1 CLI and llama.cpp build b13735 on an AMD EPYC 9V74 CPU.
The four tasks were checked with Rattle before the run. Their initial numbers
of open goals were 1 for partition, 7 for last_index, 10 for run_count and
2 for rolling_byte.

| Local Q4_K_M weights | Proved | Open | Run errors | Provider spend |
| --- | ---: | ---: | ---: | ---: |
| [Qwen2.5-Coder 0.5B Instruct](https://huggingface.co/Qwen/Qwen2.5-Coder-0.5B-Instruct-GGUF/tree/ebb2015119c907b064c512bf053e945850b5875f) | 0/4 | 4 | 0 | $0 |
| [Qwen2.5-Coder 1.5B Instruct](https://huggingface.co/Qwen/Qwen2.5-Coder-1.5B-Instruct-GGUF/tree/f86cb2c1fa58255f8052cc32aeede1b7482d4361) | 0/4 | 4 | 0 | $0 |

All eight attempts produced text. Rattle reported an error in each proposed
invariant and the prover restored the original state. These were unsuccessful
proof attempts. The benchmark runner itself completed every task. The
[comparison](results/local-qwen/comparison.json) and
[per-model reports](results/local-qwen) include timings. Other builds ran
concurrently and shared caches warmed up during the pilot, so the times
cannot rank the models. This small experiment only measures one-shot
invariant generation on these four tasks.

The verified weight files have these SHA-256 digests.

```text
1d9614638d18024d0fbb36575a15f1302a3adf044df10345688ec4f6e1c4ff32  qwen2.5-coder-0.5b-instruct-q4_k_m.gguf
cc324af070c2ecbfd324a30884d2f951a7ff756aba85cb811a6ec436933bb046  qwen2.5-coder-1.5b-instruct-q4_k_m.gguf
```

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
