#!/usr/bin/env bash
# Tags the commit of main that this runs on, and starts the Release workflow on the tag. A tag can't
# be moved or deleted, so everything is checked first. Running it again is safe.
set -euo pipefail
repo=repos/$GITHUB_REPOSITORY
fail() {
  echo "::error::$*"
  exit 1
}

[ "$GITHUB_REF" = refs/heads/main ] || fail "Run this on the branch main. Nothing was tagged."
version=$(bash security/version.sh)
[ "${VERSION#v}" = "$version" ] || fail "The version on main is $version, not the one typed. Nothing was tagged."
tag=v$version

# Every workflow that ran for this commit has to have passed. CI and Security always run.
runs=$(gh api "$repo/actions/runs?head_sha=$GITHUB_SHA&branch=main&event=push&per_page=100" \
  --jq '.workflow_runs[] | "\(.path) \(.conclusion // .status)"')
for needed in ci security; do
  grep -q "^.github/workflows/$needed.yml " <<<"$runs" ||
    fail "The checks of this commit haven't started: $needed. Try again when they have passed. Nothing was tagged."
done
if waiting=$(grep -v " success$" <<<"$runs"); then
  fail "Not every check of this commit has passed: ${waiting//$'\n'/, }. Nothing was tagged."
fi

tagged=$(gh api "$repo/git/matching-refs/tags/$tag" --jq ".[] | select(.ref == \"refs/tags/$tag\") | .ref")
if [ -n "$tagged" ]; then
  started=$(gh api "$repo/actions/workflows/release.yml/runs?branch=$tag" --jq '.workflow_runs[0].html_url // ""')
  [ -z "$started" ] || fail "$tag has a release already: $started If a job in it failed, re-run the failed jobs there."
  commit=$(gh api "$repo/commits/tags/$tag" --jq .sha)
  [ "$commit" = "$GITHUB_SHA" ] ||
    fail "$tag is on another commit, ${commit:0:7}. To release that one, run the workflow Release on the tag."
else
  gh api -X POST "$repo/git/refs" -f ref="refs/tags/$tag" -f sha="$GITHUB_SHA" --silent
fi

# GitHub starts no workflow for a tag that a workflow made, so ask for it.
run=$(gh api -X POST "$repo/actions/workflows/release.yml/dispatches" -f ref="$tag" \
  -F return_run_details=true --jq .html_url) ||
  fail "$tag is there, but its release didn't start. Run this again."
site=$GITHUB_SERVER_URL/$GITHUB_REPOSITORY
echo "$tag is tagged, and [its release is being built](${run:-$site/actions/workflows/release.yml}). When that is" \
  "done, it is on [the releases page]($site/releases/tag/$tag) and on crates.io." | tee -a "$GITHUB_STEP_SUMMARY"
