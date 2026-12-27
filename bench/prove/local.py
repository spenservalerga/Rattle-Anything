#!/usr/bin/env python3
"""Offline Qwen2.5-Coder writer for a single AnTT loop invariant. No tools or shell for the model."""

import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time


def prompt(brief, code, spec):
    # Only include the open goals, not machine paths, in a short, fixed-format context.
    goals = brief.partition("## What is open now:")[2].partition("## The contract")[0]
    return f"""<|im_start|>system
Write loop invariants in AnTT for Rattle. Return only one fenced antt block to append to
proofs/Invariants.antt. Do not repeat the module header. Use no axioms.<|im_end|>
<|im_start|>user
The invariant is a proposition over the current loop variables. A slice argument xs is
now.xs.now. A for loop over x has unprocessed suffix now.x-iterator. For a while loop
over i also supply loop-i-measure, where xs is now.xs. Here is a complete example:

from Rattle.port.crate.given use count_zeros-given
from Rattle.port.specs use count_zeros as count_zeros-spec
abbrev pub count_zeros {{𝓁}} : count_zeros-given {{𝓁, _}}
count_zeros = record {{
  loop-x = λ now. (now.n + count_zeros-spec now.x-iterator ≡ count_zeros-spec now.xs.now)
    × (now.n + length now.x-iterator ≤ length now.xs.now);
}}

Write an invariant for this different function:
{code}
Spec:
{spec}
Open goals:
{goals[:1400]}<|im_end|>
<|im_start|>assistant
```antt
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("model", type=Path)
    parser.add_argument("--llama", default="llama-completion")
    args = parser.parse_args()
    weights = args.model.resolve(strict=True)
    code = Path("src/lib.rt").read_text()
    spec = Path("specs/Lib.antt").read_text().partition("from std.Path use")[2].partition("\n")[2]
    message = prompt(sys.stdin.read(), code, spec)
    started = time.monotonic()
    with tempfile.TemporaryDirectory() as temp:
        question = Path(temp) / "prompt.txt"
        question.write_text(message)
        command = [args.llama, "--offline", "-m", weights, "--no-conversation",
                   "--no-display-prompt", "--no-warmup", "-t", "2", "-c", "4096",
                   "-n", "256", "--seed", "1", "--temp", "0", "-f", question]
        ran = subprocess.run(command, capture_output=True, text=True, stdin=subprocess.DEVNULL)
    if ran.returncode:
        raise SystemExit(ran.stderr[-1000:])
    answer = ran.stdout.strip().removeprefix("```antt").strip().split("```")[0]
    answer = answer.split("<|im_end|>")[0].strip()
    # No paths, commands or tool calls from the model. Only the checker judges the text.
    accepted = bool(answer) and not re.search(r"\b(axiom|unproved)\b", answer)
    if accepted:
        with Path("proofs/Invariants.antt").open("a") as target:
            target.write("\n" + answer + "\n")
    usage = {"model": weights.name, "dollars": 0, "wrote": accepted,
             "inference_seconds": round(time.monotonic() - started, 2)}
    with Path(os.environ["BENCH_USAGE"]).open("a") as out:
        out.write(json.dumps(usage) + "\n")
    print("Submitted an invariant." if accepted else "No usable invariant.")


if __name__ == "__main__":
    main()
