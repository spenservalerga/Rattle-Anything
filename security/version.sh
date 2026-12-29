#!/usr/bin/env bash
# Prints the version to release. Cargo, the plugin and the changelog have to agree on it.
set -euo pipefail
version=$(cargo metadata --locked --no-deps --format-version 1 | jq -er '.packages[0].version')
plugin=$(jq -er .version .claude-plugin/plugin.json)
changelog=$(awk '/^## /{print $2; exit}' CHANGELOG.md)
if [ "$plugin" != "$version" ] || [ "$changelog" != "$version" ]; then
  echo "::error::Cargo.toml has version $version, plugin.json $plugin and CHANGELOG.md $changelog" >&2
  exit 1
fi
echo "$version"
