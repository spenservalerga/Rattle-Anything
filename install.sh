#!/bin/sh
# Installs the rattle-anything command from a GitHub release of Rattle Anything:
#
#   curl -fsSL https://raw.githubusercontent.com/spenservalerga/Rattle-Anything/main/install.sh | sh
#
# It checks the download's SHA-256. If the GitHub CLI is here and signed in, it also checks that this repository's
# release workflow built the download, and installs nothing if that fails.
#
# RATTLE_ANYTHING_REQUIRE_PROVENANCE=1 installs nothing without that second check.
# RATTLE_ANYTHING_VERSION picks a release, such as v0.19.1 (default: the latest).
# RATTLE_ANYTHING_INSTALL_DIR picks the folder (default: ~/.local/bin).
# RATTLE_ANYTHING_RELEASES points at another copy of the releases page, such as a mirror.
set -eu

releases=${RATTLE_ANYTHING_RELEASES:-https://github.com/spenservalerga/Rattle-Anything/releases}
dir=${RATTLE_ANYTHING_INSTALL_DIR:-$HOME/.local/bin}
version=${RATTLE_ANYTHING_VERSION:-}

fail() {
  echo "install.sh: $*" >&2
  exit 1
}

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64 | Linux-amd64) target=x86_64-unknown-linux-musl ;;
  Darwin-arm64 | Darwin-aarch64) target=aarch64-apple-darwin ;;
  Darwin-x86_64) target=x86_64-apple-darwin ;;
  *) fail "no prebuilt binary for $(uname -s) $(uname -m); with Rust, run: cargo install rattle-anything-cli" ;;
esac

command -v curl > /dev/null || fail "needs curl"
command -v tar > /dev/null || fail "needs tar"
if command -v sha256sum > /dev/null; then
  sha() { sha256sum "$1" | cut -d ' ' -f 1; }
elif command -v shasum > /dev/null; then
  sha() { shasum -a 256 "$1" | cut -d ' ' -f 1; }
else
  fail "needs sha256sum or shasum to check the download"
fi

if [ -z "$version" ]; then
  # The latest release's page redirects to .../releases/tag/<version>.
  url=$(curl --proto "=https,file" --proto-redir "=https" -fsSLI -o /dev/null -w '%{url_effective}' "$releases/latest") ||
    fail "couldn't reach $releases/latest"
  version=${url##*/}
fi
case "$version" in
  v[0-9]*[!0-9.]* | *[!0-9.v]*) fail "invalid release tag" ;;
  v[0-9]*) echo "$version" | grep -Eq '^v[0-9]+[.][0-9]+[.][0-9]+$' || fail "invalid release tag" ;;
  *) fail "couldn't find the latest release at $releases; set RATTLE_ANYTHING_VERSION" ;;
esac

name=rattle-anything-$version-$target
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

echo "Downloading $name"
curl --proto "=https,file" --proto-redir "=https" -fsSL -o "$tmp/$name.tar.gz" "$releases/download/$version/$name.tar.gz" ||
  fail "couldn't download $releases/download/$version/$name.tar.gz"
curl --proto "=https,file" --proto-redir "=https" -fsSL -o "$tmp/$name.tar.gz.sha256" "$releases/download/$version/$name.tar.gz.sha256" ||
  fail "couldn't download the checksum for $name.tar.gz"

want=$(cut -d ' ' -f 1 < "$tmp/$name.tar.gz.sha256")
got=$(sha "$tmp/$name.tar.gz")
[ -n "$want" ] && [ "$want" = "$got" ] || fail "checksum mismatch for $name.tar.gz: expected $want, got $got"

# The checksum comes from the same page as the archive, so it finds a broken download and not a replaced one.
# No input for gh: this script may be coming in on it.
repo=spenservalerga/Rattle-Anything
if ! command -v gh > /dev/null; then
  missing="the GitHub CLI (gh) isn't installed"
elif ! gh attestation verify --help > /dev/null 2>&1 < /dev/null; then
  missing="this GitHub CLI (gh) is too old to check it"
elif ! gh auth status > /dev/null 2>&1 < /dev/null; then
  missing="the GitHub CLI isn't signed in (gh auth login)"
else
  missing=
fi
if [ -z "$missing" ]; then
  gh attestation verify "$tmp/$name.tar.gz" --repo "$repo" \
    --signer-workflow "$repo/.github/workflows/release.yml" \
    --source-ref "refs/tags/$version" --deny-self-hosted-runners < /dev/null ||
    fail "release provenance verification failed for $version"
  checked="its SHA-256 and its build provenance"
elif [ -n "${RATTLE_ANYTHING_REQUIRE_PROVENANCE:-}" ]; then
  fail "can't check the build provenance: $missing"
else
  checked="its SHA-256 only, not who built it: $missing"
fi

tar xzf "$tmp/$name.tar.gz" -C "$tmp"
[ -f "$tmp/$name/rattle-anything" ] || fail "$name.tar.gz has no rattle-anything binary"
mkdir -p "$dir"
stage=$(mktemp "$dir/.rattle-anything.XXXXXXXX")
trap 'rm -rf "$tmp"; rm -f "$stage"' EXIT
cp "$tmp/$name/rattle-anything" "$stage"
chmod 755 "$stage"
mv -f "$stage" "$dir/rattle-anything"

echo "Installed $("$dir/rattle-anything" --version) to $dir/rattle-anything"
echo "Checked $checked"
case ":$PATH:" in
  *":$dir:"*) ;;
  *) echo "Add $dir to your PATH to run it as rattle-anything." ;;
esac
echo "Next: rattle-anything doctor"
