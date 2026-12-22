#!/bin/bash
# Checks real proofs with Rattle: an example's port has to pass the whole gate, and the same port
# with a bug planted has to be refused because its proof fails. The Proofs workflow runs this.
#
#   tests/proofs.sh RATTLE_ANYTHING
#
# It needs Bazel, Go, and Rattle from `rattle-anything toolchain install` or RATTLE_HOME. The first
# run also proves Rattle's standard library, which takes most of the time.
set -euo pipefail

tool=$(realpath "$1")
examples=$(realpath "$(dirname "$0")/../examples")
work=$(mktemp -d)
cp -r "$examples" "$work/examples"
port=$work/examples/ports/utf8-rt
cleanup() {
  (cd "$port" && bazel clean --expunge) > /dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT

fail() {
  echo "proofs.sh: $1" >&2
  exit 1
}

# gate LOG EXPECTED_EXIT_STATUS
gate() {
  local status=0
  "$tool" gate "$port" --runner rattle 2>&1 | tee "$1" || status=$?
  [ "$status" = "$2" ] || fail "the gate's exit status is $status, not $2"
}

"$tool" bridge --refresh "$port"

echo "== The port as it is: every check passes"
gate "$work/right.log" 0
grep -q '^pass  proofs .* checked every proof, with no axioms' "$work/right.log" || fail "the gate doesn't say that it checked the proofs"

echo "== The port with a bug: its proof is refused"
sed -i 's/^    b & 0xC0 != 0x80$/    b \& 0xC0 != 0x40/' "$port/src/lib.rt"
! cmp -s "$port/src/lib.rt" "$examples/ports/utf8-rt/src/lib.rt" || fail "the bug wasn't planted: has the example changed?"
gate "$work/wrong.log" 1
grep -q '^FAIL  proofs' "$work/wrong.log" || fail "the gate didn't refuse the proof"
# Not for another reason, such as a build that broke.
grep -q 'the goal does not follow' "$work/wrong.log" || fail "the proof failed for another reason than the bug"

echo "== Both are as they should be."
