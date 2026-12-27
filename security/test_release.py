"""Offline release checks. Run from the repository root with cached cargo dependencies."""
import json
from pathlib import Path
import re
import subprocess
import tempfile
import unittest
import os

from sbom import inventory


class Release(unittest.TestCase):
    def test_pinned_actions(self):
        for path in Path(".github").rglob("*.yml"):
            for action in re.findall(r"^\s*(?:- )?uses:\s+(\S+)", path.read_text(), re.M):
                if not action.startswith("./"):
                    self.assertRegex(action, r"@[a-f0-9]{40}$", str(path))

    def test_inventory(self):
        for target in ("x86_64-unknown-linux-musl", "aarch64-apple-darwin", "x86_64-apple-darwin"):
            data = inventory(target)
            components = data["components"]
            names = {item["name"] for item in components}
            self.assertIn("clap", names)
            self.assertNotIn("tempfile", names)
            self.assertTrue(all(len(item["hashes"][0]["content"]) == 64 for item in components))
            refs = {item["bom-ref"] for item in components}
            refs.add(data["metadata"]["component"]["bom-ref"])
            self.assertEqual(refs, {edge["ref"] for edge in data["dependencies"]})
            for edge in data["dependencies"]:
                self.assertTrue(set(edge["dependsOn"]) <= refs)

    def test_published_assets_cannot_be_replaced_or_extended(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            (root / "dist").mkdir()
            asset = root / "dist/archive"
            asset.write_text("original")
            gh = root / "gh"
            gh.write_text("""#!/bin/bash
echo "$@" >> calls
case "$2" in
  view) if [[ "$*" == *--jq* ]]; then echo archive; else echo "$RELEASE"; fi ;;
  download) mkdir -p "$7"; printf original > "$7/archive" ;;
  *) exit 10 ;;
esac
""")
            gh.chmod(0o700)
            release = {"isDraft": False, "assets": [{"name": "archive"}]}
            env = dict(os.environ, GITHUB_REF_NAME="v1.2.3", RUNNER_TEMP=work,
                       PATH=work + ":" + os.environ["PATH"])

            def publish():
                return subprocess.run(["bash", Path("security/publish.sh").resolve()],
                                      cwd=root, env=dict(env, RELEASE=json.dumps(release)),
                                      capture_output=True).returncode

            self.assertEqual(publish(), 0)
            asset.write_text("replacement")
            self.assertNotEqual(publish(), 0)
            release["assets"] = []
            self.assertNotEqual(publish(), 0)
            self.assertNotRegex((root / "calls").read_text(), r"upload|edit|delete")


if __name__ == "__main__":
    unittest.main()
