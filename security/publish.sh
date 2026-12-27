#!/usr/bin/env bash
# Only a complete draft becomes public. A retry may reuse matching assets.
set -euo pipefail
tag=$GITHUB_REF_NAME
if ! gh release view "$tag" --json isDraft >/dev/null 2>&1; then
  awk '/^## /{n++} n==1' CHANGELOG.md | tail -n +2 > "$RUNNER_TEMP/notes"
  gh release create "$tag" --draft --verify-tag --title "$tag" --notes-file "$RUNNER_TEMP/notes"
fi
release=$(gh release view "$tag" --json assets,isDraft)
for path in dist/*; do
  name=$(basename "$path")
  if jq -e --arg name "$name" '.assets[] | select(.name == $name)' <<<"$release" >/dev/null; then
    gh release download "$tag" --pattern "$name" --dir "$RUNNER_TEMP/existing"
    cmp "$path" "$RUNNER_TEMP/existing/$name"
  else
    jq -e '.isDraft' <<<"$release" >/dev/null
    gh release upload "$tag" "$path"
  fi
done
diff <(cd dist && ls -1 | sort) <(gh release view "$tag" --json assets --jq '.assets[].name' | sort)
if jq -e '.isDraft' <<<"$release" >/dev/null; then
  gh release edit "$tag" --draft=false
fi
