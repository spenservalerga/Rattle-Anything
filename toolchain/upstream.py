#!/usr/bin/env python3
"""Detect upstream changes and prepare a reviewed compiler upgrade. Standard library + gh."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tarfile
from urllib.parse import quote

SOURCE = "repos/anthropics/rattle"
LOCK = Path(__file__).with_name("rattle.lock")


def checked(value, length=40):
    if not re.fullmatch(f"[a-f0-9]{{{length}}}", value):
        raise ValueError(f"expected exactly {length} lowercase hex digits")
    return value


def pin(text):
    def field(key, length):
        (value,) = re.findall(rf"^{key}=(.*)$", text, re.MULTILINE)
        return checked(value, length)
    return field("commit", 40), field("sha256", 64)


def update(text, revision, digest):
    pin(text)
    new = re.sub(r"^commit=.*$", "commit=" + checked(revision), text, flags=re.MULTILINE)
    return re.sub(r"^sha256=.*$", "sha256=" + checked(digest, 64), new, flags=re.MULTILINE)


def api(endpoint, **fields):
    command = ["gh", "api", endpoint]
    for name, value in fields.items():
        command.extend(["-f", f"{name}={value}"])
    return json.loads(subprocess.check_output(command))


def revisions():
    refs = {"main": checked(api(f"{SOURCE}/commits/main")["sha"])}
    releases = api(f"{SOURCE}/releases?per_page=100")
    published = [r for r in releases if not (r["draft"] or r["prerelease"])]
    if published:
        latest = max(published, key=lambda r: r["published_at"])
        tag = quote(latest["tag_name"], safe="")
        refs["release"] = checked(api(f"{SOURCE}/commits/{tag}")["sha"])
    return refs


def select(stable, refs, target, compare, seen):
    """Queue at most one costly build per run. Prefer a release over a newer tip."""
    choices = ["release", "main"] if target == "auto" else [target]
    reasons = {}
    for kind in choices:
        sha = refs.get(kind)
        if not sha or sha in reasons:
            continue
        checked(sha)
        if sha == stable:
            reasons[sha] = "already stable"
        elif target == "auto" and seen(sha):
            reasons[sha] = "already attempted"
        else:
            status = compare(stable, sha)
            if status == "ahead":
                return sha, reasons
            if status != "behind":
                raise ValueError(f"Review upstream history manually: {sha} is {status}")
            reasons[sha] = "older than stable"
    return "", reasons


def output(name, value):
    with open(os.environ["GITHUB_OUTPUT"], "a") as f:
        print(f"{name}={value}", file=f)


def discover(target):
    stable, _ = pin(LOCK.read_text())
    repo = os.environ["GITHUB_REPOSITORY"]

    def seen(sha):
        items = api(f"repos/{repo}/actions/artifacts?name=attempt-{sha}")["artifacts"]
        return any(not a["expired"] and a["workflow_run"]["head_branch"] == "main"
                   and a["workflow_run"]["head_repository_id"] == int(os.environ["GITHUB_REPOSITORY_ID"])
                   for a in items)

    def compare(base, head):
        return api(f"{SOURCE}/compare/{base}...{head}?per_page=1")["status"]

    refs = revisions()
    candidate, skipped = select(stable, refs, "auto" if target == "smoke" else target, compare, seen)
    plan = dict(stable=stable, observed=refs, skipped=skipped, selected=candidate, mode=target)
    data = json.dumps(plan, indent=2)
    Path("discovery.json").write_text(data + "\n")
    print(data)
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as f:
        print("## Rattle discovery\n\n    " + data.replace("\n", "\n    "), file=f)
    output("revision", stable if target == "smoke" else candidate)
    output("smoke", str(target == "smoke").lower())


def compiler_hash(archive, revision):
    """Read the executable from the archive without extracting or executing any files."""
    name = f"rattle-{checked(revision)[:12]}-x86_64-linux/rattle"
    digest = None
    with tarfile.open(archive, mode="r|xz") as tar:
        for entry in tar:
            if entry.name != name:
                continue
            if digest or not entry.isfile() or entry.size == 0 or not entry.mode & 0o111:
                raise ValueError("invalid or duplicate compiler in archive")
            with tar.extractfile(entry) as stream:
                digest = hashlib.file_digest(stream, "sha256").hexdigest()
    if digest is None:
        raise ValueError("compiler missing from archive")
    return digest


def verify(revision, archives, stable):
    digest = compiler_hash(archives[0], revision)
    if revision == stable[0]:
        if len(archives) != 1 or digest != stable[1]:
            raise ValueError("published compiler differs from the stable lock")
    elif (len(archives) != 2 or archives[0] == archives[1]
          or compiler_hash(archives[1], revision) != digest):
        raise ValueError("two independent builds must produce the same compiler")
    return digest


ADVICE = {
    "build": "Inspect the failing bootstrap stage and check stages 4 and 5 for differences.",
    "verify": "Compare the compiler hashes and archive layouts from both runners.",
    "cli": "Check CLI compilation, the lock format and the failing regression test.",
    "ports": "Inspect the failing port and whether Rattle rejected the planted bug for the expected reason.",
    "benchmarks": "Inspect Go coverage and gate output, then check the open goals in tasks.log.",
}


def failures():
    """Include failing steps and links without copying untrusted compiler logs."""
    repo = os.environ["GITHUB_REPOSITORY"]
    run = os.environ["GITHUB_RUN_ID"]
    try:
        entries = api(f"repos/{repo}/actions/runs/{run}/jobs?per_page=100")["jobs"]
    except (OSError, subprocess.CalledProcessError, KeyError, ValueError):
        return []
    return [{"name": job["name"], "url": job["html_url"],
             "steps": [s["name"] for s in job.get("steps", []) if s["conclusion"] == "failure"]}
            for job in entries if job["conclusion"] in ("failure", "timed_out")]


def report(revision, digest, smoke, jobs):
    checked(revision)
    failed = [name for name in ("verify", "cli", "ports", "benchmarks") if jobs[name]["result"] != "success"]
    if not smoke and jobs["build"]["result"] != "success":
        failed.insert(0, "build")
    if not failed:
        checked(digest, 64)
    result = {
        "revision": revision, "compiler_sha256": digest, "smoke": smoke,
        "run": os.environ["RUN_URL"], "tested_base": os.environ["GITHUB_SHA"],
        "jobs": {key: job["result"] for key, job in jobs.items()},
        "failed_or_skipped": failed,
        "failures": failures() if failed else [],
        "advice": ADVICE[failed[0]] if failed else None,
    }
    Path("compatibility.json").write_text(json.dumps(result, indent=2) + "\n")
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as f:
        print("## Rattle compatibility\n", revision, "\n", file=f)
        for key, status in result["jobs"].items():
            print(f"- {key}: {status}", file=f)
        if failed:
            print(f"\nInspect [{failed[0]}]({result['run']}) first. Stable is unchanged.", file=f)
            print(result["advice"], file=f)
            for job in result["failures"]:
                print(f"- [{job['name']}]({job['url']}): {', '.join(job['steps'])}", file=f)
        elif smoke:
            print("\nStable smoke test only. No upstream build or pull request.", file=f)
        else:
            print(f"\nMatching compiler SHA-256: {digest}. Review before promotion.", file=f)
    return not failed


def propose(revision, digest):
    """Only run in a fresh, trusted checkout. No artifacts or candidate code in this job."""
    base = checked(os.environ["GITHUB_SHA"])
    checked(revision)
    checked(digest, 64)
    repo = os.environ["GITHUB_REPOSITORY"]
    prefix = f"repos/{repo}"
    branch = f"rattle-upgrade/{revision}"
    if api(f"{prefix}/commits/main")["sha"] != base:
        raise ValueError("main moved during the build. Retry against current main.")
    old = LOCK.read_text()
    if pin(old)[0] == revision:
        raise ValueError("refusing to propose the stable compiler")
    if api(f"{prefix}/pulls?state=open&base=main&head={repo.split('/')[0]}:{branch}"):
        print("An upgrade PR already exists.")
        return
    LOCK.write_text(update(old, revision, digest))
    title = f"Test Rattle {revision[:12]} for promotion"
    subprocess.run(["git", "add", "--", "toolchain/rattle.lock"], check=True)
    subprocess.run(["git", "-c", "user.name=github-actions[bot]", "-c",
                    "user.email=41898282+github-actions[bot]@users.noreply.github.com",
                    "commit", "-m", title, "--", "toolchain/rattle.lock"], check=True)
    subprocess.run(["git", "push", "origin", f"HEAD:refs/heads/{branch}"], check=True)
    body = (f"Candidate https://github.com/anthropics/rattle/commit/{revision}\n\n"
            f"Compiler SHA-256: {digest}\n\n[Compatibility run]({os.environ['RUN_URL']})\n\n"
            "Review upstream changes and the two builds. Follow docs/upstream.md to publish "
            "the compiler archive before marking this ready for review. Require CI and Proofs "
            "on this PR. Do not merge on the candidate report alone.")
    subprocess.run(["gh", "pr", "create", "--draft", "--base", "main", "--head", branch,
                    "--title", title, "--body", body], check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["discover", "verify", "stage", "report", "propose"])
    parser.add_argument("archives", nargs="*", type=Path)
    parser.add_argument("--target", choices=["auto", "main", "release", "smoke"], default="auto")
    args = parser.parse_args()
    if args.command == "discover":
        discover(args.target)
        return
    revision = checked(os.environ["REVISION"])
    digest = os.environ.get("DIGEST", "")
    if args.command == "verify":
        output("digest", verify(revision, args.archives, pin(LOCK.read_text())))
    if args.command == "stage":
        LOCK.write_text(update(LOCK.read_text(), revision, digest))
    if args.command == "report":
        ok = report(revision, digest, os.environ["SMOKE"] == "true", json.loads(os.environ["JOBS"]))
        raise SystemExit(0 if ok else 1)
    if args.command == "propose":
        propose(revision, digest)


if __name__ == "__main__":
    main()
