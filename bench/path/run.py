#!/usr/bin/env python3
"""Measure the eight exported functions of Go's path package on one reproducible corpus."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import time

import corpus

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
SOURCES = {
    "path.go": "0a5024c364387eeea9ab5fe0b285f0d62355e8cd181cdbddfdfa227f6916d94c",
    "match.go": "bb88f659463a04e290492cff8d19c4d7d5c7d551db9b90b3049d3e51188d5ec8",
}
UNITS = ["is_abs", "split", "ext", "base", "clean", "dir", "join", "match_path"]


def upstream():
    root = Path(subprocess.check_output(["go", "env", "GOROOT"], text=True).strip())
    for name, expected in SOURCES.items():
        actual = hashlib.sha256((root / "src/path" / name).read_bytes()).hexdigest()
        if actual != expected:
            raise SystemExit(f"Unexpected {name} ({actual}). Reproduce with Go 1.22.12.")
    return subprocess.check_output(["go", "version"], text=True).strip()


def coverage(work):
    # Replay the same argument lists with Go's statement counters switched on.
    profile = work / "cover.out"
    subprocess.run(["go", "test", "-coverpkg=path", f"-coverprofile={profile}"],
                   cwd=work / "original", env=os.environ | {"GO111MODULE": "off"}, check=True)
    totals = {}
    for line in profile.read_text().splitlines()[1:]:
        block, size, count = line.split()
        name = block.split(":")[0]
        stats = totals.setdefault(name, {"covered": 0, "statements": 0})
        stats["statements"] += int(size)
        if int(count):
            stats["covered"] += int(size)
    if set(totals) != {f"path/{s}" for s in SOURCES}:
        raise SystemExit(f"Unexpected coverage files: {list(totals)}")
    return totals


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=REPO / "target/release/rattle-anything")
    parser.add_argument("--work", required=True, type=Path, help="a new folder for the port and measurements")
    parser.add_argument("--preview", action="store_true", help="compare only, without checking proofs")
    args = parser.parse_args()
    cli = args.binary.resolve(strict=True)
    version = upstream()
    work = args.work.resolve()
    work.mkdir(parents=True)
    port = work / "port"
    shutil.copytree(HERE / "original", work / "original")
    corpus.write(work)
    corpus.patterns(work)
    started = time.monotonic()
    subprocess.run([cli, "bridge", work / "original/path.go", "--all", "--out", port,
                    "--level", "total", "--cases", "100", "--seed", "1"], check=True)
    shutil.copyfile(HERE / "lib.rt", port / "src/lib.rt")
    with (port / "specs/Lib.antt").open("a") as spec:
        spec.write("\n" + (HERE / "absolute.antt").read_text())
    for unit in UNITS:
        name = {"match_path": "patterns", "join": "groups"}.get(unit, "paths")
        subprocess.run([cli, "record", port, "--unit", unit, "--inputs", work / f"{name}.jsonl",
                        "--no-search"], check=True)
    recorded = time.monotonic()
    statements = coverage(work)
    if sum(s["covered"] for s in statements.values()) < 181:
        raise SystemExit(f"Lost statement coverage: {statements}")
    runner = "preview" if args.preview else "rattle"
    start = time.monotonic()
    result = subprocess.run([cli, "--json", "gate", port, "--runner", runner, "--held-out", "100"],
                            text=True, stdout=subprocess.PIPE)
    elapsed = time.monotonic() - start
    (work / "gate.json").write_text(result.stdout)
    if result.returncode != 1:
        raise SystemExit(f"Expected a refusal for missing human approval. Gate exited {result.returncode}.")
    report = json.loads(result.stdout)
    print(report["text"])
    gate = report["result"]
    status = {s["name"]: s["status"] for s in gate["steps"]}
    failures = {name for name, state in status.items() if state == "fail"}
    expected = {"contract", "proofs"} if args.preview else {"contract"}
    if (report["ok"] or gate["passed"] or failures != expected or gate["units"] != UNITS
            or status.get("proofs") != ("fail" if args.preview else "pass")
            or status.get("recorded") != "pass" or status.get("held-out") != "pass"):
        raise SystemExit(f"Unexpected gate result: {status}")
    comparisons = gate["comparisons"]
    for name in UNITS:
        stats = comparisons[name]
        for key in ["recorded", "held_out"]:
            check = stats[key]
            count = 100
            if key == "recorded":
                cases = {"match_path": "patterns", "join": "groups"}.get(name, "paths")
                count += len((work / f"{cases}.jsonl").read_text().splitlines())
            if check["matched"] != count or any(check[k] for k in ("skipped", "excluded", "mismatched")):
                raise SystemExit(f"Incomplete comparison for {name}: {check}")
    measurements = {
        "go": version, "upstream_sha256": SOURCES, "coverage": statements,
        "runner": runner, "level": gate["level"], "proofs": status["proofs"],
        "gate_passed": gate["passed"], "approval": "pending",
        "prepare_and_record_seconds": round(recorded - started, 2),
        "gate_seconds": round(elapsed, 2), "comparisons": comparisons,
        "cli": subprocess.check_output([cli, "--version"], text=True).strip(),
    }
    (work / "measurements.json").write_text(json.dumps(measurements, indent=2) + "\n")
    print(f"Recorded measurements in {work}. The gate still requires human contract approval.")


if __name__ == "__main__":
    main()
