#!/bin/bash
# Collects the licenses of what a build of the command has in it, for the archives of a release.
#
#   notices/collect.sh TARGET DIR
#
# Writes DIR/libraries.txt with those of the crates, DIR/rust.html with those of Rust's standard library, and on
# Linux DIR/musl.txt. It fails if one has no license file, so that a release can't leave it out.
set -euo pipefail

target=$1
out=$2
here=$(cd "$(dirname "$0")" && pwd)
sources=${CARGO_HOME:-$HOME/.cargo}/registry/src
cd "$here/.."
mkdir -p "$out"

echo "rattle-anything has code of these libraries in it, each under the license that follows its name." > "$out/libraries.txt"
cargo fetch --locked --target "$target" > /dev/null
cargo tree --locked --target "$target" -e normal --prefix none -f '{p}|{l}' | sed 's/ (\*)$//' | sort -u |
  while IFS='|' read -r package license; do
    read -r name version _ <<< "$package"
    [ "$name" != rattle-anything-cli ] || continue
    crate=$(ls -d "$sources"/*/"$name-${version#v}" | head -n 1)
    {
      printf '\n%s\n%s %s (%s)\n' "$(printf '=%.0s' {1..80})" "$name" "${version#v}" "$license"
      found=
      for file in "$crate"/*; do
        case $(basename "$file" | tr '[:lower:]' '[:upper:]') in
          # We take the MIT license of those that offer both.
          LICENSE-APACHE*) [ ! -f "$crate/LICENSE-MIT" ] || continue ;;
          LICEN[SC]E* | COPYING* | COPYRIGHT* | NOTICE* | UNLICENSE*) ;;
          *) continue ;;
        esac
        printf '\n%s\n\n' "-- $(basename "$file")"
        cat "$file"
        found=yes
      done
      [ "$found" ] || { echo "collect.sh: $name has no license file" >&2; exit 1; }
    } >> "$out/libraries.txt"
  done

cp "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" "$out/rust.html"
case $target in
  *-musl) cp "$here/musl.txt" "$out/musl.txt" ;;
esac
