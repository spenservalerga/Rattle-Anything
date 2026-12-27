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
import hashlib
import json
import os
import queue
import re
import shutil
import subprocess
import sys
import tempfile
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
    p.add_argument("--model", action="append", default=[], metavar="LABEL=COMMAND",
                   help="compare writers under the same settings, once per model")
    p.add_argument("--execute", action="store_true", help="run the specified model commands instead of listing the plan")
    p.add_argument("--results", type=Path, default=HERE / "results")
    p.add_argument("--rounds", type=int, default=5)
    p.add_argument("--minutes", type=int, default=30, help="for one round")
    p.add_argument("--slots", type=int, default=4, help="how many tasks to run at once")
    p.add_argument("--work", type=Path, default=Path.home() / ".cache/rattle-anything/bench-prove", 
                   help="outside this repository, where the writer could find the examples' proofs")
    p.add_argument("--binary", type=Path, default=REPO / "target/release/rattle-anything")
    args = p.parse_args()
    if min(args.rounds, args.slots, args.minutes) < 1:
        p.error("rounds, slots and minutes must be positive")
    available = {t.name for t in (HERE / "tasks").iterdir() if t.is_dir()}
    names = args.tasks or sorted(available)
    if len(names) != len(set(names)) or not set(names) <= available:
        p.error("choose distinct task names from tasks/")
    if args.check and (args.command or args.model or args.name or args.execute):
        p.error("--check never runs a writer")
    if args.model:
        if args.command or args.name or len(args.model) < 2:
            p.error("use at least two --model LABEL=COMMAND entries without --with or --name")
        writers = {}
        for item in args.model:
            label, _, command = item.partition("=")
            if not valid_label(label) or label in writers or not command.strip():
                p.error("use a unique label and a nonempty command for each model")
            writers[label] = command
        print(f"{len(names)} tasks, {len(writers)} writers, up to {args.rounds} rounds of {args.minutes} minutes per task and writer")
        print("Models:", ", ".join(writers))
        if not args.execute:
            print("Plan only. Use --execute to run the writers, which may charge for usage.")
            return
        paths = [args.results / f"{n}.json" for n in [*writers, "comparison"]]
        if len(set(paths)) != len(paths) or any(path.exists() or path.is_symlink() for path in paths):
            p.error("choose new result paths and reserve the label comparison")
        prepare_results(p, args.results)
        reports = []
        for label, command in writers.items():
            run = argparse.Namespace(**vars(args))
            run.command, run.name = command, label
            run.work = args.work / label
            reports.append(suite(run, names))
        comparison = summarize(reports)
        paths[-1].write_text(json.dumps(comparison, indent=2) + "\n")
        for label, stats in comparison["models"].items():
            print(f"{label}: {stats['proved']}/{len(names)} proved, {stats['failed']} execution failures")
        if any(stats["failed"] for stats in comparison["models"].values()):
            raise SystemExit(1)
        return
    if args.execute or not (args.check or (args.command and valid_label(args.name))):
        p.error("give --with and --name, --model entries, or --check")
    if not args.check:
        prepare_results(p, args.results)
        target = args.results / f"{args.name}.json"
        if target.is_symlink() or (target.exists() and (not target.is_file() or not os.access(target, os.W_OK))):
            p.error(f"cannot write report to {target}")
    suite(args, names)


def prepare_results(parser, directory):
    """Test actual file creation before spending time on any writer."""
    try:
        directory.mkdir(parents=True, exist_ok=True)
        with tempfile.NamedTemporaryFile(dir=directory) as probe:
            probe.write(b"1")
            probe.flush()
    except OSError as error:
        parser.error(f"cannot write results in {directory}: {error}")


def valid_label(name):
    return bool(name and re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_.-]*", name))


def identity(names):
    """Keep comparisons tied to one exact set of questions and toolchain."""
    digest = hashlib.sha256()
    for name in sorted(names):
        for filename in [name + ".py", "lib.rt", "Lib.antt"]:
            data = (HERE / "tasks" / name / filename).read_bytes()
            digest.update(f"{name}/{filename}:{len(data)}:".encode())
            digest.update(data)
    return {"tasks_sha256": digest.hexdigest(),
            "toolchain_lock": (REPO / "toolchain/rattle.lock").read_text().splitlines()}


def summarize(reports):
    first = reports[0]
    names = list(first["tasks"])
    summary = {"setup": first["setup"], "models": {}, "tasks": {n: {} for n in names}}
    for report in reports:
        label = report["name"]
        if label in summary["models"] or report["setup"] != first["setup"] or set(report["tasks"]) != set(names):
            raise ValueError("models must be distinct and run the same tasks with the same settings")
        rows = list(report["tasks"].values())
        stats = {"proved": 0, "failed": 0, "seconds": sum(row["seconds"] for row in rows),
                 "rounds": sum(len(row.get("rounds", [])) for row in rows),
                 "dollars": round(sum(row["dollars"] for row in rows), 2)
                 if all("dollars" in row for row in rows) else None}
        for name, row in report["tasks"].items():
            status = "failed" if "failed" in row else "proved" if row["proved"] else "open"
            if name in {"total", "prefix_sums"} and status == "proved":
                raise ValueError(f"unexpected proof of a false claim: {name}")
            summary["tasks"][name][label] = status
            if status != "open":
                stats[status] += 1
        stats["open"] = len(names) - stats["proved"] - stats["failed"]
        summary["models"][label] = stats
    return summary


def suite(args, names):
    setup = identity(names) | {"rounds": args.rounds, "minutes": args.minutes, "slots": args.slots,
                               "binary_sha256": hashlib.sha256(args.binary.read_bytes()).hexdigest()}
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
    out = args.results / f"{args.name}.json"
    report = {
        "name": args.name,
        "setup": setup,
        "command": args.command.replace(f"{REPO}/", "") if not args.model else "(supplied separately)",
        "rounds": args.rounds,
        "minutes": args.minutes,
        "proved": proved,
        "of": len(names),
        "tasks": {n: done[n] for n in names},
    }
    out.write_text(json.dumps(report, indent=1) + "\n")
    return report


def words(r):
    if "failed" in r:
        return f"failed: {r['failed']}"
    if "open" in r and "rounds" not in r:
        return f"{r['open']} goals to prove ({r['seconds']} s)"
    how = f"{len(r['rounds'])} rounds, {r['seconds']} s"
    if "dollars" in r:
        how += f", ${r['dollars']:.2f}"
    return f"proved ({how})" if r["proved"] else f"NOT proved, {r['open']} goals open ({how})"


def one(args, name, port):
    task = HERE / "tasks" / name
    prepare(args.binary.resolve(), task, port)
    contract = (port / "specs/Lib.antt").read_text(), clauses(port)
    original = port.parent / f"{name}.py"
    given = original.read_bytes()
    command = [args.binary.resolve(), "prove", port, "--json"]
    if args.command:
        command += ["--with", args.command, "--rounds", str(args.rounds), "--minutes", str(args.minutes)]
    # The writer runs `rattle-anything` too, and may say in this file what each round cost.
    tool = port.parent / "bin/rattle-anything"
    tool.parent.mkdir(exist_ok=True)
    shutil.copy(args.binary, tool)
    usage = port.parent / "usage.jsonl"
    usage.unlink(missing_ok=True)
    env = os.environ | {"PATH": f"{tool.parent}:{os.environ['PATH']}", "BENCH_USAGE": str(usage)}
    ran = subprocess.run(command, capture_output=True, text=True, env=env)
    try:
        said = json.loads(ran.stdout)["result"]
    except (ValueError, KeyError):
        raise RuntimeError(ran.stdout + ran.stderr) from None
    if (port / "specs/Lib.antt").read_text() != contract[0] or clauses(port) != contract[1]:
        raise RuntimeError("the contract isn't the task's any more")
    if original.read_bytes() != given:
        raise RuntimeError("the original changed")
    if type(said["proved"]) is not bool or (said["proved"] and ran.returncode != 0):
        raise RuntimeError("inconsistent proof result")
    result = {"proved": said["proved"]}
    if not said["proved"]:
        result["open"] = said["open"]
        if said["errors"]:
            result["errors"] = said["errors"]
            if args.check:
                raise RuntimeError("\n".join(said["errors"]))
    if args.command:
        result["rounds"] = said["rounds"]
        if usage.exists():
            result["usage"] = [json.loads(l) for l in usage.read_text().splitlines()]
            result["dollars"] = round(sum(c.get("dollars", 0) for c in result["usage"]), 2)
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
