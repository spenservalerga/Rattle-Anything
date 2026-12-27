#!/usr/bin/env bash
# Apply once the required checks exist on main. Never overwrite existing rules.
set -euo pipefail
cd "$(dirname "$0")"
repo=repos/spenservalerga/Rattle-Anything
for file in main.json tags.json; do
  name=$(jq -er .name "$file")
  rules=$(gh api --paginate "$repo/rulesets" --jq '.[].name')
  if grep -Fxq "$name" <<<"$rules"; then
    echo "Review existing ruleset: $name"
  else
    gh api -X POST "$repo/rulesets" --input "$file" --jq .html_url
  fi
done
for setting in private-vulnerability-reporting vulnerability-alerts immutable-releases; do
  gh api -X PUT "$repo/$setting" --silent
  gh api "$repo/$setting"
done
