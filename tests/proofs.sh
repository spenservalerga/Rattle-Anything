#!/bin/bash
# Checks real proofs with Rattle: the ports in examples/ have to pass the whole gate, and the same
# ports with a bug planted have to be refused because a proof fails. The Proofs workflow runs this.
#
#   tests/proofs.sh RATTLE_ANYTHING [PART/PARTS]
#
# With 2/4, it checks the second of four parts of the ports, which can run on different machines.
# It needs Bazel, Go, and Rattle from `rattle-anything toolchain install` or RATTLE_HOME. The first
# run also proves Rattle's standard library, which takes most of the time.
set -euo pipefail

tool=$(realpath "$1")
part=${2:-1/1}
parts=${part#*/}
part=${part%/*}
[ "$part" -ge 1 ] && [ "$part" -le "$parts" ]
examples=$(realpath "$(dirname "$0")/../examples")
work=$(mktemp -d)
cp -r "$examples" "$work/examples"
cleanup() {
  for port in "$work"/examples/ports/*-rt; do
    (cd "$port" && bazel clean --expunge) > /dev/null 2>&1 || true
  done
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
  "$tool" gate "$port" --runner rattle --junit "$1.xml" 2>&1 | tee "$1" || status=$?
  [ "$status" = "$2" ] || fail "the gate's exit status is $status, not $2"
  python3 - "$1.xml" "$status" <<'CHECK'
import sys
import xml.etree.ElementTree as ET

suite = ET.parse(sys.argv[1]).getroot()
failed = suite.findall("testcase/failure")
assert int(suite.get("tests")) == len(suite.findall("testcase"))
assert int(suite.get("failures")) == len(failed)
assert suite.get("errors") == "0"
assert bool(failed) == (sys.argv[2] == "1")
assert (suite.find("testcase[@name='proofs']/failure") is not None) == bool(failed)
CHECK
}

# check NAME BUG REASON: the port passes, and with the sed script BUG it is refused, for that reason.
check() {
  port=$work/examples/ports/$1
  "$tool" bridge --refresh "$port"

  echo "== $1 as it is: every check passes"
  gate "$work/right.log" 0
  grep -q '^pass  proofs .* checked every proof, with no axioms' "$work/right.log" || fail "the gate doesn't say that it checked the proofs"

  if [ "$1" = larger-rt ]; then
    # Only the temporary copy of the already locked test fixture. No production keys.
    git init -q "$work/examples"
    ssh-keygen -q -t ed25519 -N '' -f "$work/fixture"
    ssh-keygen -q -t ed25519 -N '' -f "$work/reporter"
    "$tool" contract sign "$port" --key "$work/fixture"
    strict() {
      "$tool" gate "$port" --runner rattle --strict --signers "$work/fixture.pub" \
        --report-key "$work/reporter" "$@"
    }
    verify() {
      "$tool" evidence "$port" --signers "$work/fixture.pub" --report-signers "$work/reporter.pub" "$@"
    }
    cat > "$work/rattle-project.json" <<'INVENTORY'
{"version":1,"components":[{"kind":"port","name":"larger","path":"examples/ports/larger-rt","minimum":"correct"}]}
INVENTORY
    "$tool" verify-project "$work/rattle-project.json" --run --strict --signers "$work/fixture.pub" --json > "$work/project.json"
    python3 - "$work/project.json" <<'REPORT'
import json, sys
with open(sys.argv[1]) as stream:
    report = json.load(stream)["result"]
assert report["passed"] and report["gates_passed"] == 1
assert report["components"][0]["status"] == "locked-proof"
REPORT
    strict --bundle "$work/first"
    head1=$(sha256sum "$work/first" | cut -d' ' -f1)
    verify --head "$head1" "$work/first"
    strict --previous "$head1" --bundle "$work/second"
    head2=$(sha256sum "$work/second" | cut -d' ' -f1)
    verify --head "$head2" "$work/first" "$work/second"
    if verify --head "$head2" "$work/first"; then fail "truncated history accepted"; fi
    if verify --head "$head2" "$work/second"; then fail "missing predecessor accepted"; fi
    sed 's/"requested_held_out":100/"requested_held_out":1/' "$work/first" > "$work/edited"
    edited=$(sha256sum "$work/edited" | cut -d' ' -f1)
    if verify --head "$edited" "$work/edited"; then fail "edited report accepted"; fi
  fi

  echo "== $1 with a bug: its proof is refused"
  sed -i "$2" "$port/src/lib.rt"
  ! cmp -s "$port/src/lib.rt" "$examples/ports/$1/src/lib.rt" || fail "the bug wasn't planted: has the example changed?"
  if [ "$1" = larger-rt ] && verify --head "$head2" "$work/first" "$work/second"; then
    fail "stale evidence accepted"
  fi
  gate "$work/wrong.log" 1
  grep -q '^FAIL  proofs' "$work/wrong.log" || fail "the gate didn't refuse the proof"
  # Not for another reason, such as a build that broke.
  grep -q "$3" "$work/wrong.log" || fail "the proof failed for another reason than the bug"
  # Another port may link to this one's files.
  cp "$examples/ports/$1/src/lib.rt" "$port/src/lib.rt"
  (cd "$port" && bazel clean --expunge) > /dev/null 2>&1
}

port_larger() {
  # Wrong for one number in 256, when it is the smaller one.
  check larger-rt 's/if x < y {/if x < y \&\& x != 77 {/' 'goal returns, .*result ≡ specs.larger x y'
  grep -q '^pass  held-out' "$work/wrong.log" || fail "a case found the bug that only the proof should"
  # `<=` for `<` is the same function, so `mutate` has to find that its proof holds.
  "$tool" bridge --refresh "$port"
  "$tool" mutate "$port" --runner rattle --proofs | tee "$work/mutate.log"
  grep -q '^same .*`<` → `<=`: missed by cases, STILL PROVES$' "$work/mutate.log" || fail "mutate refuses a change that changes nothing"
  # Independent, unsigned theorems in the same Rattle workspace.
  rel="$port/relations"
  mkdir -p "$rel/src" "$rel/proofs"
  cp "$(dirname "$0")/relations/lib.rt" "$rel/src/lib.rt"
  cp "$(dirname "$0")/relations/Lib.antt" "$rel/proofs/Lib.antt"
  "$tool" roundtrip "$rel" encode decode
  "$tool" roundtrip "$rel" keep keep --domain bytes
  if "$tool" roundtrip "$rel" encode wrong > "$work/wrong-relation.log" 2>&1; then fail "wrong inverse accepted"; fi
  grep -q "goal returns" "$work/wrong-relation.log" || fail "wrong inverse failed for an unrelated reason"
  cmp "$rel/src/lib.rt" "$(dirname "$0")/relations/lib.rt"
  "$tool" equivalent "$rel" encode decode
  if "$tool" equivalent "$rel" encode wrong > "$work/unequal.log" 2>&1; then fail "unequal functions accepted"; fi
  grep -q "goal returns" "$work/unequal.log" || fail "unequal functions failed for an unrelated reason"
  # A port that calls something else `u8` proves nothing about u8, though its own functions fit each other.
  for disguise in 'pub type u8 = bool;' 'use hidden::u8; mod hidden { pub type u8 = bool; }'; do
    printf '#![targets("x86_64-linux")]\n%s\n%s\n' "$disguise" \
      '#[total] pub fn encode(x: u8) -> u8 ensures { result ≡ x } { x }' > "$rel/src/lib.rt"
    for command in roundtrip equivalent; do
      if "$tool" "$command" "$rel" encode encode > "$work/disguise.log" 2>&1; then fail "$command took bool for u8"; fi
      grep -q 'expected `bool`, found `u8`' "$work/disguise.log" || fail "$command refused a disguised u8 for another reason"
    done
  done
  cp "$(dirname "$0")/relations/lib.rt" "$rel/src/lib.rt"
  bash "$(dirname "$0")/relations/cross.sh" "$tool" "$work"
  # Exercise a separately compiled module in this disposable copy only.
  sed -i '/^#!\[targets/a mod helper;' "$port/src/lib.rt"
  sed -i '/^    if x < y/i\    let _ = helper::bump(x);' "$port/src/lib.rt"
  cat > "$port/src/helper.rt" <<'HELPER'
#[total]
pub fn bump(x: u8) -> usize
    ensures { result ≡ x + 2 }
{
    x as usize + 2
}
HELPER
  "$tool" mutate "$port" --runner rattle --proofs --file src/helper.rt --json > "$work/modules.json"
  python3 - "$work/modules.json" <<'MODULES'
import json, sys
with open(sys.argv[1]) as stream:
    report = json.load(stream)["result"]
assert report["files"]["src/helper.rt"]["refused_by_proof"] == 2
assert all(r["mutant"]["file"] == "src/helper.rt" for r in report["results"])
MODULES
  cp "$examples/ports/larger-rt/src/lib.rt" "$port/src/lib.rt"
  rm "$port/src/helper.rt"
  (cd "$port" && bazel clean --expunge) > /dev/null 2>&1
}

port_utf8() {
  # One of the 256 entries of the table for the first byte, that of 0xF2, says too little of what may come next.
  check utf8-rt 's/S5, S6, S6, S6, S7/S5, S6, S5, S6, S7/' 'all_below 256 agrees ≡ true'
}

port_qoi() {
  # A picture more than 65,535 pixels wide or high would open as a smaller one. No case has one.
  check qoi-rt 's/out.push((n \/ 0x1_0000 % 256) as u8);/out.push(0);/' 'right after `known.borrow-push.new ++`'
  grep -q '^pass  recorded' "$work/wrong.log" || fail "a case found the bug that only the proof should"
}

port_life() {
  # The bug in examples/media/gate.gif: every case passes, so only the proof can refuse it.
  check life-rt 's/^    let x = i % width;$/    if width == 4099 { return 0; }\n&/' 'goal returns-then-width-eq4099'
  grep -q '^pass  held-out' "$work/wrong.log" || fail "a case found the bug that only the proof should"
  # `mutate` has Rattle's quick look refuse a bug, where it can.
  "$tool" bridge --refresh "$port"
  "$tool" mutate "$port" --runner rattle --proofs --max 1 | tee "$work/mutate.log"
  [ "$(grep -c '^killed .*, refused by the proof$' "$work/mutate.log")" = 3 ] || fail "the proof doesn't refuse a planted bug"
  (cd "$port" && bazel clean --expunge) > /dev/null 2>&1
}

port_life_fast() {
  # 256 cells at a time, up to one place too far: on some boards it reads past the last word. Two of the
  # recorded cases show it too.
  check life-fast-rt 's/across < left - 4 {$/across <= left - 4 {/' 'goal four_words-next-requires'
}

port_life_video() {
  # A file that lost its last 8 bytes would open as if it were whole.
  check life-video-rt 's/^    if due > 0 { None } else/    if due == 1 { return Some(words); }\n&/' 'goal returns-then-due-eq1'
  grep -q '^pass  recorded' "$work/wrong.log" || fail "a case found the bug that only the proof should"
}

port_world() {
  # Fails on more than four billion untouched blocks in a row.
  check world-rt 's/((end - i) as u64).ilog2()/((end - i) as u32).ilog2()/' 'goal cast-k'
  grep -q '^pass  recorded' "$work/wrong.log" || fail "a case found the bug that only the proof should"
}

port_qr() {
  # Two digits swapped in one of 32 numbers, which few texts need: readers can't read their codes.
  check qr-rt 's/0x4AA0/0x4A0A/' 'formats (8 \* known.args.level + known.args.mask)'
  # None of the recorded texts needs it. Three of the damaged codes that the port's reader is tried on do.
  grep -q '^FAIL  recorded  `qr`: 288/288 match$' "$work/wrong.log" || fail "a recorded text found the bug that only the proof should"
  # A reader that doesn't look at a block's last check sum, and so makes up a text for a few codes that are past mending.
  check qr-rt 's/^    k == count$/    count - k <= 1/' 'has `is_le` (expected)'
  grep -q '^pass  held-out' "$work/wrong.log" || fail "a case found the bug that only the proof should"
}

port_primes() {
  # Right as far as the original goes, and a guess where it gives up: the version that games the tests.
  check primes-rt 's/^    let n = n as usize;$/    if n > 10000 { return n \/ 13; }\n&/' 'goal returns-then-n-gt10000'
  grep -q '^pass  held-out' "$work/wrong.log" || fail "a case found the bug that only the proof should"
  # `improve` keeps version 4 again after version 3, and no version that is proved but not faster.
  "$tool" bridge --refresh "$port"
  sed -i '$d' "$port/versions/log.jsonl"
  rm -r "$port/versions/4"
  echo "== primes-rt: improve keeps a proved version that is faster"
  "$tool" improve "$port" --note "Again" | tee "$work/improve.log"
  grep -q '^Kept, as version 4: Again$' "$work/improve.log" || fail "improve didn't keep it"
  echo "== primes-rt: improve refuses a proved version that isn't faster"
  rm "$port"/proofs/*.antt
  cp "$port"/versions/3/src/* "$port/src/"
  cp "$port"/versions/3/proofs/* "$port/proofs/"
  ! "$tool" improve "$port" --note "Back to the sieve" > "$work/improve.log" || fail "improve kept a slower version"
  cat "$work/improve.log"
  grep -q 'proved, but not faster' "$work/improve.log" || fail "improve refused it for another reason"
  cmp "$port/src/lib.rt" "$port/versions/4/src/lib.rt" || fail "improve didn't put version 4 back"
  # `prove`, with a script for an AI: first it makes the claim easier, then it guesses, and then it writes the proof.
  echo "== primes-rt: prove goes on until Rattle accepts the proof, of the claim that was locked"
  cp "$port/proofs/Invariants.antt" "$work/answer.antt"
  sed -i '/^abbrev pub/,$d' "$port/proofs/Invariants.antt"
  cat > "$work/writer.sh" << 'END'
round=$(($(cat "$work/round") + 1))
echo $round > "$work/round"
cat > "$work/brief$round.md"
case $round in
  1) sed -i '/ensures/d' src/lib.rt; echo '-- easier' >> specs/Lib.antt; echo "made it easier" ;;
  2) echo 'guess = refl' >> proofs/Invariants.antt; echo "guessed" ;;
  3) cp "$work/answer.antt" proofs/Invariants.antt; echo "wrote the invariants" ;;
esac
END
  echo 0 > "$work/round"
  work=$work "$tool" prove "$port" --with "sh $work/writer.sh" --rounds 4 | tee "$work/prove.log"
  grep -q 'You changed .*specs/Lib.antt' "$work/prove.log" || fail "prove doesn't say that the writer changed the spec"
  grep -q '^Round 2, .* That is worse than before' "$work/prove.log" || fail "prove kept a guess that Rattle can't read"
  grep -q '^Proved: the whole gate passes, against the locked contract' "$work/prove.log" || fail "prove didn't get to the end"
  [ "$(cat "$work/round")" = 3 ] || fail "prove went on after the proof"
  cmp "$port/specs/Lib.antt" "$examples/ports/primes-rt/specs/Lib.antt" || fail "prove let the writer change the spec"
  (cd "$port" && bazel clean --expunge) > /dev/null 2>&1
}

port_ship() {
  # A row that is cut to 32 bits, which no cave under 20 GB shows. The first version made much the same mistake.
  check ship-rt 's/^    if left < 2 /    let bottom = bottom as u32 as u64;\n&/' 'the other has `known.bottom.result` (found)'
  grep -q '^pass  held-out' "$work/wrong.log" || fail "a case found the bug that only the proof should"
}

port_ship_3d() {
  # A cell's number that is cut to 32 bits, which no cave under 4 GB shows.
  check ship-3d-rt 's/let row = \(.*\);/let row = (\1) as u32 as u64;/' 'goal cast-row, .* < (2 ^ 32)'
  grep -q '^pass  held-out' "$work/wrong.log" || fail "a case found the bug that only the proof should"
}

port_leaves() {
  # A gap that is rounded down, so up to a micrometre short of what the proof needs.
  check leaves-rt 's/ + 2_315_399_999_999) / + 2_215_400_000_000) /' 'has `2215400000000` (left)'
  grep -q '^pass  recorded' "$work/wrong.log" || fail "a case found the bug that only the proof should"
  grep -q '^pass  held-out' "$work/wrong.log" || fail "a case found the bug that only the proof should"
}

port_wc() {
  # A line count that is cut to 32 bits, which no input under 4 GB shows.
  check wc-rt 's/^    put(&mut line, l, lines);$/    put(\&mut line, l, lines as u32 as usize);/' 'goal cast-.* < (2 ^ 32)'
  grep -q '^pass  held-out' "$work/wrong.log" || fail "a case found the bug that only the proof should"
  # The program around it is proved too, and the gate says so.
  grep -q '^pass  program .* Rattle proved it. The whole program: when it exits' "$work/right.log" || fail "the gate doesn't say that the whole program is proved"
  echo "== wc-rt with a bug in its shell: a read that fails looks like the end of the input"
  "$tool" bridge --refresh "$port"
  shell=$port/shell/wc/src/main.rt
  cp "$shell" "$work/main.rt"
  sed -i 's/let count = io::read(INPUT, &mut buffer)?;/let count = match io::read(INPUT, \&mut buffer) { Ok(count) => count, Err(_) => 0 };/' "$shell"
  ! cmp -s "$shell" "$work/main.rt" || fail "the bug wasn't planted: has the shell changed?"
  ! (cd "$port" && bazel build //shell/wc:wc) > "$work/shell.log" 2>&1 || fail "Rattle built the shell with a bug"
  cat "$work/shell.log"
  grep -q 'read-count-requires' "$work/shell.log" || fail "the shell's build failed for another reason than the bug"
  # The gate also refuses any shell that isn't the generated one.
  ! "$tool" lint "$port" > "$work/lint.log" || fail "lint takes a shell that was edited"
  grep -q 'shell/wc/src/main.rt.*not the generated file' "$work/lint.log" || fail "lint doesn't name the edited shell"
  "$tool" bridge --refresh "$port"
  (cd "$port" && bazel build //shell/wc:wc && bazel clean --expunge) > /dev/null 2>&1 || fail "the shell doesn't build once it is as generated"
}

port_grep() {
  # A limit on lines that no test comes near.
  check grep-rt 's/^    let mut at: usize = 0;$/    if line.len() > 65536 { return false; }\n&/' 'goal returns-then-len-gt65536'
  grep -q '^pass  recorded' "$work/wrong.log" || fail "a case found the bug that only the proof should"
  grep -q '^pass  held-out' "$work/wrong.log" || fail "a case found the bug that only the proof should"
  grep -q '^pass  program .* Rattle proved it. The whole program: when it exits, it has read all of the files' "$work/right.log" || fail "the gate doesn't say that the whole program is proved"
  echo "== grep-rt with a bug in its shell: a file that can't be read to its end looks whole"
  "$tool" bridge --refresh "$port"
  shell=$port/shell/grep/src/main.rt
  cp "$shell" "$work/main.rt"
  sed -i 's/Err(Errno(error)) => return Err(error),/Err(Errno(_)) => return Ok(bytes),/' "$shell"
  ! cmp -s "$shell" "$work/main.rt" || fail "the bug wasn't planted: has the shell changed?"
  ! (cd "$port" && bazel build //shell/grep:grep) > "$work/shell.log" 2>&1 || fail "Rattle built the shell with a bug"
  cat "$work/shell.log"
  grep -q 'HasReadAll known.args.file' "$work/shell.log" || fail "the shell's build failed for another reason than the bug"
  echo "== grep-rt with a weaker contract: the shell is still proved, and says less"
  sed -i '/^    ensures { result ≡ specs.grep files.now args.now }$/d' "$port/src/lib.rt"
  sed -i 's/"level": "correct"/"level": "panic-free"/' "$port/rattle-anything.json"
  "$tool" bridge --refresh "$port"
  ! grep -q 'proved = False' "$port/shell/grep/BUILD.bazel" || fail "the shell isn't proved"
  "$tool" diff "$port" --runner rattle | tee "$work/weak.log"
  grep -q 'through the built program (shell/grep): 200/200 match' "$work/weak.log" || fail "the shell doesn't build with a weaker contract"
  (cd "$port" && bazel clean --expunge) > /dev/null 2>&1
}

port_museum() {
  check museum-rt 's/let middle = .*/let middle = (low + high) \/ 2;/' 'goal overflow_add-middle'
  grep -q '^pass  held-out' "$work/wrong.log" || fail "a case found the bug that only the proof should"
  # The contract of the search lets it return any of several equal places, and the gate finds that by itself.
  grep -q '^NOTE  strength  `find`: LEAVES ROOM' "$work/right.log" || fail "the gate doesn't say that the contract leaves room"
  grep -q 'find(\[3, 3\], 3) = 0, where the original says 1' "$work/right.log" || fail "the gate has no example of the room"
  grep -q '`heartbeat`: allows only one answer' "$work/right.log" || fail "the gate doesn't say that the contract allows one answer"
  # Each famous bug in examples/museum/bugs is refused for the reason that the examples page gives.
  "$tool" bridge --refresh "$port"
  while read -r bug goal; do
    echo "== museum-rt with $bug: $goal is open"
    patch -s -p1 -d "$port" < "$examples/museum/bugs/$bug.diff"
    ! "$tool" goals "$port" > "$work/goals.log" || fail "no goal is open with $bug"
    cat "$work/goals.log"
    grep -q ", $goal\$" "$work/goals.log" || fail "$goal isn't open with $bug"
    patch -s -R -p1 -d "$port" < "$examples/museum/bugs/$bug.diff"
  done << 'END'
binary-search overflow_add-middle
heartbleed index-requires
zune loop-left-smaller
goto-fail returns-clause-safe
END
  "$tool" goals "$port"
}

port_any_type() {
  # A largest item that is the last of several equal ones. No case can show it, since equal strings are the same string,
  # but the contract is for every type that has an order.
  check any-type-rt 's/if items\[best\] < items\[i\]/if items[best] <= items[i]/' 'check the values shown by hand'
  grep -q '^pass  recorded' "$work/wrong.log" || fail "a case found the bug that only the proof should"
  grep -q '^pass  held-out' "$work/wrong.log" || fail "a case found the bug that only the proof should"
  "$tool" bridge --refresh "$port"
  sed -i 's/if items\[best\] < items\[i\]/if items[best] <= items[i]/' "$port/src/lib.rt"
  ! "$tool" goals "$port" > "$work/goals.log" || fail "no goal is open with the bug"
  grep -q '= `Equal`' "$work/goals.log" || fail "Rattle doesn't name the case that the bug gets wrong"
  echo "== any-type-rt with a wrong area for one shape: that shape's impl is refused"
  cp "$examples/ports/any-type-rt/src/lib.rt" "$port/src/lib.rt"
  sed -i 's/self.w as u32 \* self.h as u32/self.w as u32 + self.h as u32/' "$port/src/lib.rt"
  ! "$tool" goals "$port" > "$work/goals.log" || fail "no goal is open with a wrong area"
  cat "$work/goals.log"
  grep -q 'impl-Shape-for-Rect-area' "$work/goals.log" || fail "the open goal isn't about the shape"
  (cd "$port" && bazel clean --expunge) > /dev/null 2>&1
}

# In an order that gives parts of much the same length.
ports=(qr primes utf8 museum ship any_type grep wc life_fast life_video world qoi life leaves ship_3d larger)
for dir in "$examples"/ports/*-rt; do
  name=$(basename "$dir" -rt)
  declare -F "port_${name//-/_}" > /dev/null || fail "no check for $name"
done
[ "$(declare -F | grep -c ' port_')" = "${#ports[@]}" ] || fail "\`ports\` leaves one out"
for i in "${!ports[@]}"; do
  [ $((i % parts)) != $((part - 1)) ] || "port_${ports[$i]}"
done

echo "== All are as they should be."
