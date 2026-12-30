"""Offline release checks. Run from the repository root with cached cargo dependencies."""
import json
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import unittest
import os

from sbom import inventory


def project(root, cargo, plugin, changelog):
    """What the scripts read of a repository, with these versions in it."""
    for folder in ("src", "security", ".claude-plugin"):
        (root / folder).mkdir()
    for script in ("version.sh", "tag.sh"):
        shutil.copy(Path("security") / script, root / "security")
    (root / "src/lib.rs").touch()
    (root / "Cargo.toml").write_text(f'[package]\nname = "x"\nversion = "{cargo}"\n')
    (root / ".claude-plugin/plugin.json").write_text(json.dumps({"version": plugin}))
    (root / "CHANGELOG.md").write_text(f"# Changes\n\n## {changelog} (today)\n\n## 1.0.0\n")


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

    def test_the_button_tags_only_a_tested_version_and_starts_its_release(self):
        version, tag, head = "1.2.3", "v1.2.3", "a" * 40
        passed = {f".github/workflows/{name}.yml": "success" for name in ("ci", "security", "proofs")}

        def press(typed=version, ref="refs/heads/main", checks=passed, tagged=None, release=None, starts=True,
                  changelog=version):
            """The exit status, and what it asked GitHub to change."""
            answers = {
                f"actions/runs?head_sha={head}&branch=main&event=push&per_page=100": {"workflow_runs": [
                    {"path": path, "status": "completed" if end else "in_progress", "conclusion": end}
                    for path, end in checks.items()]},
                # GitHub matches the start of a name.
                f"git/matching-refs/tags/{tag}": [{"ref": f"refs/tags/{tag}{more}"}
                                                 for more in ([""] if tagged else []) + ["0"]],
                f"commits/tags/{tag}": {"sha": tagged},
                f"actions/workflows/release.yml/runs?branch={tag}": {
                    "workflow_runs": [{"html_url": release}] if release else []},
            }
            with tempfile.TemporaryDirectory() as work:
                root = Path(work)
                project(root, version, version, changelog)
                (root / "answers").write_text(json.dumps(answers))
                (root / "changes").touch()
                gh = root / "gh"
                gh.write_text("""#!/bin/bash
set -e
if [ "$2 $3" = "-X POST" ]; then
  echo "${@:4}" >> "$WORK/changes"
  [[ "$4" != */dispatches ]] || { $STARTS; echo https://run; }
else
  jq -e --arg path "${2#repos/o/r/}" '.[$path]' "$WORK/answers" | jq -r "$4"
fi
""")
                gh.chmod(0o700)
                env = dict(os.environ, WORK=work, STARTS="true" if starts else "false", VERSION=typed,
                           PATH=work + ":" + os.environ["PATH"], GITHUB_REPOSITORY="o/r", GITHUB_REF=ref,
                           GITHUB_SHA=head, GITHUB_SERVER_URL="https://github.com",
                           GITHUB_STEP_SUMMARY=str(root / "summary"))
                done = subprocess.run(["bash", "security/tag.sh"], cwd=root, env=env, capture_output=True, text=True)
                self.assertEqual(done.returncode != 0, "::error::" in done.stdout + done.stderr, done)
                return done.returncode == 0, (root / "changes").read_text().splitlines()

        make = f"repos/o/r/git/refs -f ref=refs/tags/{tag} -f sha={head} --silent"
        start = (f"repos/o/r/actions/workflows/release.yml/dispatches -f ref={tag} "
                 "-F return_run_details=true --jq .html_url")
        self.assertEqual(press(), (True, [make, start]))
        self.assertEqual(press(typed=tag), (True, [make, start]))
        # A press whose release didn't start can be repeated.
        self.assertEqual(press(starts=False), (False, [make, start]))
        self.assertEqual(press(tagged=head), (True, [start]))

        nothing = (False, [])
        self.assertEqual(press(typed="0.0.1"), nothing)
        self.assertEqual(press(typed=""), nothing)
        # As main is between two releases.
        self.assertEqual(press(changelog="Unreleased"), nothing)
        self.assertEqual(press(ref="refs/heads/other"), nothing)
        self.assertEqual(press(checks={}), nothing)
        for name in passed:
            self.assertEqual(press(checks={**passed, name: "failure"}), nothing)
            self.assertEqual(press(checks={**passed, name: "cancelled"}), nothing)
            self.assertEqual(press(checks={**passed, name: None}), nothing)
        for name in ("ci", "security"):
            without = {path: end for path, end in passed.items() if name not in path}
            self.assertEqual(press(checks=without), nothing)
        self.assertEqual(press(tagged=head, release="https://run"), nothing)
        self.assertEqual(press(tagged="b" * 40), nothing)

    def test_the_files_agree_on_the_version(self):
        for cargo, plugin, changelog in (("1.2.3",) * 3, ("1.2.4", "1.2.3", "1.2.3"),
                                         ("1.2.3", "1.2.4", "1.2.3"), ("1.2.3", "1.2.3", "Unreleased")):
            with tempfile.TemporaryDirectory() as work:
                project(Path(work), cargo, plugin, changelog)
                done = subprocess.run(["bash", "security/version.sh"], cwd=work, capture_output=True, text=True)
                agree = cargo == plugin == changelog
                self.assertEqual((done.returncode == 0, done.stdout), (agree, cargo + "\n" if agree else ""))


if __name__ == "__main__":
    unittest.main()
