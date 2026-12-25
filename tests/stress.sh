#!/bin/bash
# Checks that `stress` finds what the proofs leave out: a port that Rattle proves right and that dies on a long list, and
# one that Rattle's compiler and rustc build into programs with different answers. The Proofs workflow runs this.
#
#   tests/stress.sh RATTLE_ANYTHING
#
# It needs Bazel, and Rattle from `rattle-anything toolchain install` or RATTLE_HOME. With Rattle's standard library
# proved already, it takes less than a minute.
set -euo pipefail

tool=$(realpath "$1")
here=$(realpath "$(dirname "$0")/../examples/stress")
work=$(mktemp -d)
cleanup() {
  (cd "$work/zeros" && bazel clean --expunge) > /dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT
cd "$work"

fail() {
  echo "stress.sh: $1" >&2
  exit 1
}

echo "== A port that is proved and runs out of stack"
"$tool" bridge "$here/zeros.py" zeros --sig 'fn zeros(xs: &[u8]) -> usize' --level correct --out zeros
cp "$here/zeros.rt" zeros/src/lib.rt
cat "$here/zeros-specs.antt" >> zeros/specs/Lib.antt
cat "$here/zeros-invariants.antt" >> zeros/proofs/Invariants.antt
"$tool" record zeros
# Only here, where this script wrote the contract. A user's is theirs to lock.
"$tool" contract lock zeros
"$tool" gate zeros --runner rattle | tee gate.log
grep -q '^pass  proofs .* checked every proof, with no axioms' gate.log || fail "Rattle didn't check the proofs"
"$tool" stress zeros --runner rattle | tee stress.log
grep -q '^\*\*It grows with `xs`,\*\*.*\*\*It runs out with about .* items in `xs`, and the program dies\.' stress.log ||
  fail "it doesn't say that the port runs out of stack"
grep -q 'gave the same answer to all' stress.log || fail "the two builds differ"
"$tool" trust zeros | grep -q '`zeros`: .*it ran out of stack' || fail "the page on trust doesn't say it"

echo "== A mistake in Rattle's compiler"
"$tool" bridge "$here/third.py" third --sig 'fn third(xs: &[u8]) -> u8' --out third
cp "$here/third.rs" third/src/lib.rs
status=0
"$tool" stress third --runner unproved | tee stress.log || status=$?
[ "$status" = 1 ] || fail "the exit status is $status, not 1"
grep -q '`third(\[0, 1\])`' stress.log || fail "it doesn't give the smallest input"

echo "== Both are as they should be."
