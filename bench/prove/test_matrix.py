"""Exercise the coordinator offline. No model or proof checker is started."""
import contextlib
import io
import json
import os
import subprocess
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

import local
import run


class Matrix(unittest.TestCase):
    def invoke(self, *args):
        with patch.object(sys, "argv", ["run.py", *args]), contextlib.redirect_stdout(io.StringIO()):
            run.main()

    def test_plan_and_validation_never_launch_writers(self):
        with patch.object(run, "suite") as suite, contextlib.redirect_stderr(io.StringIO()):
            self.invoke("--model", "a=one", "--model", "b=two")
            for args in [
                ["--check", "--with", "writer"],
                ["--model", "a=one", "--model", "a=two"],
                ["--model", "../a=one", "--model", "b=two"],
                ["--model", "a=one", "--model", "comparison=two", "--execute"],
                ["--check", "runs", "runs"], ["--check", "../other"],
                ["--slots", "0", "--check"], ["--name", "../old", "--with", "one"],
            ]:
                with self.assertRaises(SystemExit) as e:
                    self.invoke(*args)
                self.assertEqual(e.exception.code, 2)
            suite.assert_not_called()

    def test_unusable_results_stop_before_any_writer(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(run, "suite") as suite, \
             contextlib.redirect_stderr(io.StringIO()):
            blocked = Path(tmp) / "file"
            blocked.touch()
            for mode in [("--with", "one", "--name", "a"),
                         ("--model", "a=one", "--model", "b=two", "--execute")]:
                with self.assertRaises(SystemExit) as e:
                    self.invoke(*mode, "--results", str(blocked / "run"))
                self.assertEqual(e.exception.code, 2)
                suite.assert_not_called()
                with patch.object(tempfile, "NamedTemporaryFile", side_effect=PermissionError), \
                     self.assertRaises(SystemExit) as e:
                    self.invoke(*mode, "--results", tmp)
                self.assertEqual(e.exception.code, 2)
                suite.assert_not_called()

    def test_each_model_sees_all_tasks_and_its_own_workdir(self):
        seen = set()

        def measure(args, name, port):
            self.assertTrue(args.results.is_dir())
            self.assertTrue(port.is_relative_to(args.work))
            self.assertEqual(args.work.name, args.name)
            seen.add((args.name, name))
            if args.name == "b" and name == "runs":
                raise RuntimeError("writer failed")
            return {"proved": args.name == "a", "rounds": [{}], "open": 2, "dollars": 0.1}

        with tempfile.TemporaryDirectory() as tmp, patch.object(run, "one", measure):
            out = Path(tmp) / "experiments" / "run-1"
            args = ["runs", "hex", "--model", "a=one", "--model", "b=two", "--execute",
                    "--slots", "1", "--work", tmp, "--binary", __file__, "--results", str(out)]
            with self.assertRaises(SystemExit) as e:
                self.invoke(*args)
            self.assertEqual(e.exception.code, 1)
            self.assertEqual(seen, {(m, t) for m in "ab" for t in ("runs", "hex")})
            summary = json.loads((out / "comparison.json").read_text())
            self.assertEqual(summary["tasks"]["runs"], {"a": "proved", "b": "failed"})
            self.assertEqual(summary["models"]["a"]["dollars"], 0.2)
            self.assertIsNone(summary["models"]["b"]["dollars"])
            self.assertEqual(summary["models"]["b"]["open"], 1)
            self.assertEqual(summary["models"]["b"]["failed"], 1)
            with self.assertRaises(SystemExit) as e, contextlib.redirect_stderr(io.StringIO()):
                self.invoke(*args)
            self.assertEqual(e.exception.code, 2)

    def test_local_writer_is_offline_and_only_appends_an_invariant(self):
        with tempfile.TemporaryDirectory() as tmp, contextlib.chdir(tmp):
            for name in ["src", "specs", "proofs"]:
                Path(name).mkdir()
            Path("src/lib.rt").write_text("unchanged")
            Path("specs/Lib.antt").write_text("specification")
            Path("weights.gguf").touch()
            target = Path("proofs/Invariants.antt")
            target.write_text("header")
            output = subprocess.CompletedProcess([], 0, "answer```ignored", "")
            with patch.object(sys, "argv", ["local.py", "weights.gguf"]), \
                 patch.object(sys, "stdin", io.StringIO("task")), \
                 patch.dict(os.environ, BENCH_USAGE="usage.jsonl"), \
                 patch.object(local.subprocess, "run", return_value=output) as launch, \
                 contextlib.redirect_stdout(io.StringIO()):
                local.main()
            self.assertIn("--offline", launch.call_args.args[0])
            self.assertEqual(target.read_text(), "header\nanswer\n")
            self.assertEqual(Path("src/lib.rt").read_text(), "unchanged")
            self.assertEqual(Path("specs/Lib.antt").read_text(), "specification")
            self.assertEqual(json.loads(Path("usage.jsonl").read_text())["dollars"], 0)

    def test_inconsistent_experiments_and_impossible_proofs_are_refused(self):
        a = {"name": "a", "setup": {"rounds": 2}, "tasks": {"total": {"proved": False, "seconds": 1}}}
        for b in [
            a, dict(a, name="b", setup={"rounds": 3}), dict(a, name="b", tasks={}),
            dict(a, name="b", tasks={"total": {"proved": True, "seconds": 1}}),
        ]:
            with self.assertRaises(ValueError):
                run.summarize([a, b])


if __name__ == "__main__":
    unittest.main()
