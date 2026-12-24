#!/usr/bin/env python3
"""Has Claude Code write the proofs, as a command for `rattle-anything prove --with`:

    python3 bench/prove/run.py --with "python3 $PWD/bench/prove/claude.py" --name claude

It can read the port and Rattle's own folder, change files in proofs/ and run `rattle-anything goals`, and nothing else: no
other command, no connectors, no settings of yours. All rounds of a port together may cost up to $BENCH_BUDGET dollars
(default 10) at list prices, which is how Claude Code counts, also for a plan that isn't paid by use.
"""

import json
import os
import subprocess
import sys
from pathlib import Path

usage = Path(os.environ.get("BENCH_USAGE", ".rattle-anything/usage.jsonl"))
calls = [json.loads(l) for l in usage.read_text().splitlines()] if usage.exists() else []
left = float(os.environ.get("BENCH_BUDGET", "10")) - sum(c["dollars"] for c in calls)
if left < 0.1:
    print("the money for this port is used up")
    sys.exit(0)

toolchain = Path(os.environ.get("RATTLE_TOOLCHAIN") or Path.home() / ".local/share/rattle-anything/toolchain")
allowed = [
    "Read(./**)",
    f"Read(/{toolchain}/**)",
    "Edit(./proofs/**)",
    "Bash(rattle-anything goals:*)",
    "Bash(rattle-anything explain:*)",
]
command = [
    "claude", "-p", "--output-format", "json", "--no-session-persistence",
    "--setting-sources", "", "--strict-mcp-config", "--disable-slash-commands",
    "--tools", "Read,Edit,Write,Grep,Glob,Bash", "--permission-mode", "dontAsk",
    "--add-dir", str(toolchain),
    "--max-budget-usd", f"{left:.2f}",
    "--allowedTools", *allowed,
]  # fmt: skip
# Nothing that ties it to a session that this may run in.
mine = ("CLAUDECODE", "CLAUDE_CODE_MESSAGING_SOCKET", "CLAUDE_CODE_MESSAGING_TOKEN", "CLAUDE_CODE_TEE_SDK_STDOUT")
env = {k: v for k, v in os.environ.items() if k not in mine}
ran = subprocess.run(command, stdin=sys.stdin, capture_output=True, text=True, env=env)
try:
    said = json.loads(ran.stdout)
    said = said[-1] if isinstance(said, list) else said
    cost = said["total_cost_usd"]
except (ValueError, KeyError, IndexError):
    print((ran.stdout + ran.stderr)[-2000:], file=sys.stderr)
    sys.exit(1)
denied = [d.get("tool_name") for d in said.get("permission_denials", [])]
call = {"dollars": cost, "turns": said.get("num_turns"), "end": said.get("subtype"), "denied": len(denied)}
with usage.open("a") as f:
    f.write(json.dumps(call) + "\n")
print(said.get("result") or said.get("subtype"))
