"""Offline coordinator tests. No GitHub writes, bootstrap or model calls."""
import contextlib
import io
import hashlib
import shutil
import subprocess
import json
import os
from pathlib import Path
import tarfile
import tempfile
import unittest
from unittest.mock import patch

import upstream as u

OLD, NEW, TIP = "1" * 40, "2" * 40, "3" * 40
LOCK = f"# pinned\ncommit={OLD}\nsha256={'a'*64}\n"


class Compatibility(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.enterContext(contextlib.chdir(tmp.name))
        self.enterContext(patch.dict(os.environ, GITHUB_SHA=OLD, GITHUB_RUN_ID="42", GITHUB_REPOSITORY="example/project",
                                     GITHUB_STEP_SUMMARY="summary", RUN_URL="https://example.org/run"))
        self.enterContext(patch.object(u, "LOCK", Path("lock")))
        u.LOCK.write_text(LOCK)

    def test_watch_latest_published_release_and_main(self):
        releases = [dict(draft=False, prerelease=False, published_at="2025", tag_name="v1/rc"),
                    dict(draft=False, prerelease=True, published_at="2026", tag_name="next")]
        with patch.object(u, "api", side_effect=[{"sha": TIP}, releases, {"sha": NEW}]) as api:
            self.assertEqual(u.revisions(), {"release": NEW, "main": TIP})
            self.assertTrue(api.call_args.args[0].endswith("/commits/v1%2Frc"))
        with patch.object(u, "api", side_effect=[{"sha": OLD}, []]):
            self.assertEqual(u.revisions(), {"main": OLD})

    def test_selection_and_manual_retry(self):
        def choose(release, main, seen=(), target="auto", status="ahead"):
            return u.select(OLD, {"main": main, "release": release}, target,
                            lambda a, b: status, lambda rev: rev in seen)[0]

        self.assertEqual(choose(OLD, OLD), "")
        self.assertEqual(choose(NEW, TIP), NEW)
        self.assertEqual(choose(NEW, TIP, [NEW]), TIP)
        self.assertEqual(choose(NEW, NEW, [NEW]), "")
        self.assertEqual(choose(NEW, TIP, [NEW], "release"), NEW)
        self.assertEqual(choose(None, TIP, status="behind"), "")
        with self.assertRaises(ValueError):
            choose(None, TIP, status="diverged")

    def test_stage_only_valid_pin(self):
        self.assertEqual(u.pin(u.update(LOCK, NEW, "b"*64)), (NEW, "b"*64))
        for revision, digest in [(NEW + "\n", "a"*64), (NEW, "bad"), ("main", "a"*64)]:
            with self.assertRaises(ValueError):
                u.update(LOCK, revision, digest)
        with self.assertRaises(ValueError):
            u.pin(LOCK + f"commit={NEW}\n")

    def test_candidate_packaging_and_stable_mismatch_end_to_end(self):
        # Call the same shell dispatcher as the two hosted bootstrap jobs.
        shutil.copy(Path(u.__file__).with_name("build.sh"), "build.sh")
        Path("rattle.lock").write_text(LOCK)
        root = Path("source/rattle")
        (root / "bootstrap").mkdir(parents=True)
        (root / "bootstrap/notices.sh").write_text("mkdir -p build/notices\n")
        compiler = root / "build/stage5/rattle"
        compiler.parent.mkdir(parents=True)
        compiler.write_bytes(b"test compiler")
        archives = []
        for replica in ("a", "b"):
            subprocess.run(["bash", "build.sh", "candidate-archive", "source", replica],
                           check=True, capture_output=True)
            archives.append(Path(replica) / f"rattle-{OLD[:12]}-x86_64-linux.tar.xz")
        digest = u.verify(OLD, archives, (NEW, "c"*64))
        self.assertEqual(digest, hashlib.sha256(compiler.read_bytes()).hexdigest())
        cmd = ["bash", "build.sh", "pack", "source", "stable"]
        failed = subprocess.run(cmd, capture_output=True)
        self.assertEqual(failed.returncode, 1)
        self.assertIn(b"rattle.lock expects", failed.stderr)
        Path("rattle.lock").write_text(u.update(LOCK, OLD, digest))
        subprocess.run(cmd, check=True, capture_output=True)

    def test_two_builds_required_and_stable_smoke_checks_the_pin(self):
        def pack(file, content, count=1):
            with tarfile.open(file, "w:xz") as archive:
                for _ in range(count):
                    proof = tarfile.TarInfo(f"rattle-{NEW[:12]}-x86_64-linux/rattle")
                    proof.mode, proof.size = 0o755, len(content)
                    archive.addfile(proof, io.BytesIO(content))

        pack("a", b"right")
        pack("b", b"right")
        pack("c", b"wrong")
        pack("duplicate", b"right", 2)
        digest = u.verify(NEW, ["a", "b"], u.pin(LOCK))
        self.assertEqual(u.verify(NEW, ["a"], (NEW, digest)), digest)
        for bad in [["a"], ["a", "a"], ["a", "c"], ["a", "duplicate"]]:
            with self.assertRaises(ValueError):
                u.verify(NEW, bad, u.pin(LOCK))
        with self.assertRaises(ValueError):
            u.verify(NEW, ["c"], (NEW, digest))

    @patch.object(u, "api", return_value={"jobs": []})
    def test_report_fails_closed(self, _api):
        jobs = {key: {"result": "success"} for key in ("build", "verify", "cli", "ports", "benchmarks")}
        self.assertTrue(u.report(NEW, "a"*64, False, jobs))
        for key in jobs:
            jobs[key]["result"] = "skipped"
            self.assertFalse(u.report(NEW, "a"*64, False, jobs))
            data = json.loads(Path("compatibility.json").read_text())
            self.assertEqual(data["failed_or_skipped"], [key])
            self.assertEqual(u.report(OLD, "a"*64, True, jobs), key == "build")
            jobs[key]["result"] = "success"

    def test_diagnosis_links_failing_step_and_ignores_successful_jobs(self):
        broken = {"name": "ports (3)", "html_url": "https://example.org/job", "conclusion": "failure",
                  "steps": [{"name": "proofs.sh", "conclusion": "failure"}]}
        with patch.object(u, "api", return_value={"jobs": [broken, {"conclusion": "success"}]}):
            self.assertEqual(u.failures(), [{"name": "ports (3)", "url": "https://example.org/job",
                                            "steps": ["proofs.sh"]}])
        with patch.object(u, "api", side_effect=OSError):
            self.assertEqual(u.failures(), [])

    def test_proposal_is_draft_and_only_stages_the_pin(self):
        with patch.object(u, "api", side_effect=[{"sha": OLD}, []]), patch.object(u.subprocess, "run") as run:
            u.propose(NEW, "b"*64)
            calls = [c.args[0] for c in run.call_args_list]
            self.assertEqual(calls[0], ["git", "add", "--", "toolchain/rattle.lock"])
            self.assertEqual(calls[-1][:4], ["gh", "pr", "create", "--draft"])
            self.assertNotIn("--force", calls[-2])
            self.assertEqual(u.pin(u.LOCK.read_text()), (NEW, "b"*64))

    def test_changed_base_and_existing_pr_never_push(self):
        with patch.object(u, "api", side_effect=[{"sha": TIP}, {"sha": OLD}, [{"number": 1}]]), \
             patch.object(u.subprocess, "run") as run:
            with self.assertRaises(ValueError):
                u.propose(NEW, "b"*64)
            u.propose(NEW, "b"*64)
            run.assert_not_called()
            self.assertEqual(u.LOCK.read_text(), LOCK)


if __name__ == "__main__":
    unittest.main()
