#!/usr/bin/env python3
"""Measures how much of a fixed set of ports `rattle-anything prove --with COMMAND` can prove.

    python3 bench/prove/run.py --check                    # each port gives the right answers, and has goals to prove
    python3 bench/prove/run.py --with "COMMAND" --name me # writes bench/prove/results/me.json, failures included

Each task in tasks/ is an original in Python, the port and its spec, with no proof. A task counts as proved only if
`prove` says so, which takes the whole gate. The contracts stay unlocked, and the summary compares them with the ones
in tasks/ afterwards. Needs Bazel and Rattle's toolchain. The tasks take turns in a few folders, since each folder that
Bazel builds in takes over a gigabyte.
"""

import argparse
import json
import queue
import re
import shutil
import subprocess
import sys
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
MARK = "\n-- TODO: say what `"


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("tasks", nargs="*", help="only these (default: all)")
    p.add_argument("--with", dest="command", help="the writer, as for `rattle-anything prove`")
    p.add_argument("--name", help="what to call the results, and the file they go to")
    p.add_argument("--check", action="store_true", help="run no writer, only check the tasks")
    p.add_argument("--rounds", type=int, default=5)
    p.add_argument("--minutes", type=int, default=30, help="for one round")
    p.add_argument("--slots", type=int, default=4, help="how many tasks to run at once")
    p.add_argument("--work", type=Path, default=REPO / "target/bench-prove")
    p.add_argument("--binary", type=Path, default=REPO / "target/release/rattle-anything")
    args = p.parse_args()
    if not args.check and not (args.command and args.name):
        p.error("give --with and --name, or --check")
    names = args.tasks or sorted(t.name for t in (HERE / "tasks").iterdir())
    todo, done, lock = queue.Queue(), {}, threading.Lock()
    for name in names:
        todo.put(name)

    def work(slot):
        while True:
            try:
                name = todo.get_nowait()
            except queue.Empty:
                return
            start = time.time()
            try:
                result = one(args, name, args.work.resolve() / f"slot{slot}/port")
            except Exception as e:  # a failure to run is a result too, and never a proof
                result = {"proved": False, "failed": str(e)[-2000:]}
            result["seconds"] = round(time.time() - start)
            with lock:
                done[name] = result
                print(f"{name:15} {words(result)}", flush=True)

    slots = [threading.Thread(target=work, args=(i,)) for i in range(args.slots)]
    for t in slots:
        t.start()
    for t in slots:
        t.join()
    if args.check:
        bad = [n for n in names if "failed" in done[n]]
        print(f"{len(names) - len(bad)} of {len(names)} tasks are fine")
        sys.exit(bool(bad))
    proved = sum(done[n]["proved"] for n in names)
    print(f"{proved} of {len(names)} proved")
    out = HERE / f"results/{args.name}.json"
    out.parent.mkdir(exist_ok=True)
    report = {
        "name": args.name,
        "command": args.command,
        "rounds": args.rounds,
        "minutes": args.minutes,
        "proved": proved,
        "of": len(names),
        "tasks": {n: done[n] for n in names},
    }
    out.write_text(json.dumps(report, indent=1) + "\n")


def words(r):
    if "failed" in r:
        return f"failed: {r['failed']}"
    if "open" in r and "rounds" not in r:
        return f"{r['open']} goals to prove ({r['seconds']} s)"
    how = f"{len(r['rounds'])} rounds, {r['seconds']} s"
    return f"proved ({how})" if r["proved"] else f"NOT proved, {r['open']} goals open ({how})"


def one(args, name, port):
    task = HERE / "tasks" / name
    prepare(args.binary.resolve(), task, port)
    contract = (port / "specs/Lib.antt").read_text(), clauses(port)
    command = [args.binary.resolve(), "prove", port, "--json"]
    if args.command:
        command += ["--with", args.command, "--rounds", str(args.rounds), "--minutes", str(args.minutes)]
    ran = subprocess.run(command, capture_output=True, text=True)
    try:
        said = json.loads(ran.stdout)["result"]
    except (ValueError, KeyError):
        raise RuntimeError(ran.stdout + ran.stderr) from None
    if (port / "specs/Lib.antt").read_text() != contract[0] or clauses(port) != contract[1]:
        raise RuntimeError("the contract isn't the task's any more")
    result = {"proved": said["proved"]}
    if not said["proved"]:
        result["open"] = said["open"]
        if said["errors"]:
            result["errors"] = said["errors"]
            if args.check:
                raise RuntimeError("\n".join(said["errors"]))
    if args.command:
        result["rounds"] = said["rounds"]
        # What it wrote, proved or not.
        kept = args.work / "proofs" / (args.name or "check") / name
        if kept.exists():
            shutil.rmtree(kept)
        shutil.copytree(port / "proofs", kept)
    elif said["proved"]:
        raise RuntimeError("nothing is left to prove, so it measures nothing")
    return result


def clauses(port):
    return (port / "src/lib.rt").read_text()


def prepare(binary, task, port):
    """A fresh port of the task. The folder itself stays: Bazel's server quits without it, and the next build is slow."""
    port.mkdir(parents=True, exist_ok=True)
    for old in port.iterdir():
        if old.is_dir() and not old.is_symlink():
            shutil.rmtree(old)
        else:
            old.unlink()
    name = task.name
    source = (task / "lib.rt").read_text()
    original = port.parent / f"{name}.py"
    shutil.copy(task / f"{name}.py", original)
    sig = re.search(r"pub (fn .*)", source).group(1)
    run(binary, "bridge", original, name, "--sig", sig, "--level", "correct", "--out", port)
    lib = port / "src/lib.rt"
    head = "".join(l for l in lib.read_text().splitlines(True) if l.startswith(("//!", "#![")))
    lib.write_text(f"{head}\n{source}")
    spec = port / "specs/Lib.antt"
    imports, mark, _ = spec.read_text().partition(MARK)
    if not mark:
        raise RuntimeError(f"no place for the spec in:\n{imports}")
    spec.write_text(f"{imports}\n{(task / 'Lib.antt').read_text()}")
    run(binary, "record", port)
    run(binary, "diff", port, "--runner", "preview")


def run(*command):
    ran = subprocess.run(command, capture_output=True, text=True)
    if ran.returncode:
        raise RuntimeError(f"{command[1]}: {ran.stdout}{ran.stderr}")


if __name__ == "__main__":
    main()
