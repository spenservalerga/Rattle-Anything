#!/bin/bash
# Checks what skills/rattle-anything/writing.md says of Rattle, by building small programs with
# `rattle-anything build`, that `build` and `run` do what it says, and that the programs in
# examples/life and examples/snake run. The Proofs workflow runs this.
#
#   tests/writing.sh RATTLE_ANYTHING
#
# It needs Rattle from `rattle-anything toolchain install` or RATTLE_HOME, and takes seconds.
set -euo pipefail

tool=$(realpath "$1")
guide=$(realpath "$(dirname "$0")/../skills/rattle-anything/writing.md")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export RATTLE_ANYTHING_CACHE=$work/cache
cd "$work"

fail() {
  echo "writing.sh: $1" >&2
  exit 1
}

# works NAME OUTPUT: the program on standard input builds and prints that.
works() {
  cat > "$1.rs"
  "$tool" build "$1.rs" > "$1.log" 2>&1 || { cat "$1.log"; fail "$1 doesn't build"; }
  local got
  got=$("./$1" < /dev/null) || fail "$1 failed when run"
  [ "$got" = "$2" ] || fail "$1 printed '$got', not '$2'"
  echo "ok  $1"
}

# refused NAME MESSAGE: the program on standard input doesn't build, for that reason.
refused() {
  cat > "$1.rs"
  ! "$tool" build "$1.rs" > "$1.log" 2>&1 || fail "$1 builds now: writing.md says that Rattle lacks it"
  grep -qF -- "$2" "$1.log" || { cat "$1.log"; fail "$1 is refused for another reason"; }
  [ ! -e "$1" ] || fail "$1 left a program"
  echo "ok  $1 (refused)"
}

echo "== What there is"
works collections '[("a", 2), ("b", 1)] 3' <<'P'
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
fn main() {
    let mut m = HashMap::new();
    for w in "a b a".split_whitespace() { *m.entry(w.to_string()).or_insert(0) += 1; }
    let mut v: Vec<_> = m.into_iter().collect();
    v.sort();
    let b: BTreeMap<i32, Rc<i32>> = [(1, Rc::new(3))].into_iter().collect();
    println!("{:?} {}", v, b[&1]);
}
P
works language '8 1 12 true' <<'P'
trait Shape { fn sides(&self) -> i32; }
struct Dot;
impl Shape for Dot { fn sides(&self) -> i32 { 1 } }
macro_rules! twice { ($e:expr) => { $e * 2 }; }
fn parse() -> Result<i32, Box<dyn std::error::Error>> { Ok("12".parse::<i32>()?) }
fn main() {
    let shapes: Vec<Box<dyn Shape>> = vec![Box::new(Dot)];
    println!("{} {} {} {}", twice!(4), shapes.iter().map(|s| s.sides()).sum::<i32>(), parse().unwrap(), include_str!("language.rs").len() > 9);
}
P
works system 'hi 0 true true 0.479' <<'P'
use std::io::BufRead;
fn main() {
    std::fs::write("note.txt", "hi").unwrap();
    let lines = std::io::stdin().lock().lines().count();
    let tcp = std::net::TcpListener::bind("127.0.0.1:0").is_ok();
    let unix = std::os::unix::net::UnixStream::connect("/nonexistent").is_err();
    let t = std::time::Instant::now();
    assert!(t.elapsed().as_secs() < 60);
    println!("{} {lines} {tcp} {unix} {:.3}", std::fs::read_to_string("note.txt").unwrap(), 0.5f32.sin());
}
P
works threads '42 7 [2, 4, 6, 8] 3 1' <<'P'
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, mpsc};
static COUNT: AtomicU32 = AtomicU32::new(2);
static ONCE: OnceLock<Vec<i32>> = OnceLock::new();
fn main() {
    let joined = std::thread::spawn(|| 6 * 7).join().unwrap();
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || send.send(7).unwrap());
    let mut v = vec![1, 2, 3, 4];
    std::thread::scope(|s| {
        for part in v.chunks_mut(2) { s.spawn(move || for x in part { *x *= 2; }); }
    });
    let pair = Arc::new((Mutex::new(false), Condvar::new()));
    let other = pair.clone();
    std::thread::spawn(move || { *other.0.lock().unwrap() = true; other.1.notify_one(); });
    let mut ready = pair.0.lock().unwrap();
    while !*ready { ready = pair.1.wait(ready).unwrap(); }
    COUNT.fetch_add(1, Ordering::Relaxed);
    println!("{joined} {} {v:?} {} {}", receive.recv().unwrap(), COUNT.load(Ordering::Relaxed), ONCE.get_or_init(|| vec![1]).len());
}
P

echo "== What there isn't"
refused crates 'nothing named `rand`' <<< 'use rand::Rng; fn main() {}'
refused command 'nothing named `Command`' <<< 'fn main() { std::process::Command::new("ls").status().unwrap(); }'
refused foreign 'foreign code through' <<< 'unsafe extern "C" { fn getpid() -> i32; } fn main() { println!("{}", unsafe { getpid() }); }'
refused intrinsics 'nothing named `arch`' <<< 'use std::arch::x86_64::*; fn main() {}'
refused assembly 'nothing named `arch`' <<< 'use std::arch::asm; fn main() {}'
refused static_mut 'static mut' <<< 'static mut X: i32 = 1; fn main() { unsafe { X = 2; } }'
refused union_ 'error' <<< 'union U { a: u32, b: f32 } fn main() { let u = U { a: 1 }; println!("{}", unsafe { u.b }); }'
refused include_bytes 'no macro named `include_bytes`' <<< 'fn main() { println!("{}", include_bytes!("note.txt").len()); }'
refused volatile 'read_volatile' <<< 'fn main() { let x = 3; println!("{}", unsafe { std::ptr::read_volatile(&x) }); }'
refused to_bits 'no method `to_bits`' <<< 'use std::simd::prelude::*; fn main() { let a: Simd<f32, 8> = Simd::splat(1.5); println!("{:?}", a.to_bits().to_array()); }'
refused from_bits 'from_bits' <<< 'use std::simd::prelude::*; fn main() { let a: Simd<u32, 8> = Simd::splat(1); let b: Simd<f32, 8> = Simd::from_bits(a); println!("{:?}", b.to_array()); }'
refused simd_clamp 'no method `simd_clamp`' <<< 'use std::simd::prelude::*; fn main() { let a: Simd<f32, 8> = Simd::splat(9.0); println!("{:?}", a.simd_clamp(a, a).to_array()); }'
refused gather_or_default 'gather_or_default' <<< 'use std::simd::prelude::*; fn main() { let i: Simd<usize, 4> = Simd::splat(0); println!("{:?}", Simd::gather_or_default(&[1.0f32], i).to_array()); }'
refused const_vector 'only a `const fn` can be called here' <<< 'use std::simd::prelude::*; const A: Simd<f32, 4> = Simd::from_array([1.0; 4]); fn main() { println!("{:?}", A.to_array()); }'
refused usize_lanes 'CastLanes<usize' <<< 'use std::simd::prelude::*; fn main() { let a: Simd<i32, 8> = Simd::splat(3); println!("{:?}", a.cast::<usize>().to_array()); }'

echo "== What to use for vectors, with the code in the guide"
{
  echo 'use std::simd::prelude::*;'
  sed -n '/^```rust$/,/^```$/{//!p}' "$guide"
  cat <<'P'
const TABLE: [f32; 4] = [1.0, 2.0, 3.0, 4.0];
#[inline(always)]
fn table() -> Simd<f32, 4> { Simd::from_array(TABLE) }
fn main() {
    let low = -(1 << 22) + 1;
    let mut k = low;
    while k <= -low {
        let whole = I::splat(k);
        assert!(to_float(whole) == whole.cast::<f32>() && to_int(whole.cast::<f32>()) == whole, "{}", k);
        k += 1;
    }
    let nearest = to_int(F::splat(2.75)).to_array()[0];
    let clamped = F::splat(9.0).simd_max(F::splat(0.0)).simd_min(F::splat(1.0)).to_array()[0];
    let gathered = Simd::gather_or(&TABLE, Simd::<usize, 4>::splat(2), Simd::splat(0.0)).to_array()[0];
    println!("{nearest} {clamped} {gathered} {}", table().to_array()[1]);
}
P
} | works vectors '3 1 3 2'

echo "== build and run"
mkdir -p src/deep
echo 'mod deep; fn main() { println!("{} {:?}", deep::code::seven(), std::env::args().skip(1).collect::<Vec<_>>()); std::process::exit(3); }' > src/main.rs
echo 'pub mod code;' > src/deep/mod.rs
echo 'pub fn seven() -> i32 { 7 }' > src/deep/code.rs
status=0
got=$("$tool" run --release src/main.rs --release -x 'a b' 2> run.log) || status=$?
[ "$status $got" = '3 7 ["--release", "-x", "a b"]' ] || { cat run.log; fail "run gave $status $got"; }
[ ! -e main ] || fail "run left a program in the current folder"
"$tool" build src/main.rs -o out && "$tool" build --release src/main.rs -o out
file=$(od -An -tx1 -N20 out | tr -d ' \n')
[ "${file:0:8}${file:36:4}" = 7f454c463e00 ] || fail "out isn't an x86-64 program"
# A failed build leaves the program that was there.
cp out before
echo 'fn main() { nothing() }' > src/main.rs
! "$tool" build src/main.rs -o out 2> /dev/null || fail "a broken program was built"
cmp -s out before || fail "a failed build changed the last program"
echo 'struct D; impl Drop for D { fn drop(&mut self) { println!("dropped"); } } fn main() { let _d = D; panic!("boom"); }' > panics.rs
status=0
got=$( ("$tool" run panics.rs) 2> run.log) || status=$?
[ "$status$got" = 132 ] && grep -q boom run.log || { cat run.log; fail "a panic gave $status $got"; }
printf '#[unconfined]\nfn main() { println!("plain"); }\n' > plain.rt
[ "$("$tool" run plain.rt 2> /dev/null)" = plain ] || fail "a .rt program doesn't run"
[ -f "$("$tool" toolchain path)/rattle/tests/dialect/README.md" ] || fail "toolchain path isn't Rattle's folder"

echo "== The example that animates a proved port"
life=$(realpath "$(dirname "$guide")/../../examples/life/main.rs")
"$tool" build --release "$life" -o life && ./life --ppm 121 2 > life.ppm
frame=$(($(stat -c %s life.ppm) / 121))
at() { tail -c +$((frame * $1 + 1)) life.ppm | head -c "$frame" | sha256sum; }
[ "$(at 60)" = "$(at 120)" ] && [ "$(at 60)" != "$(at 61)" ] || fail "its scene doesn't repeat after 60 generations"

echo "== The example that races two proved ports"
"$tool" build --release "$(dirname "$life")/race.rs" -o race
./race 1 > /dev/null 2> race.log || { cat race.log; fail "the race's two boards differ"; }
grep -q 'the boards are the same' race.log || { cat race.log; fail "the race doesn't compare its boards"; }

echo "== The example that packs a recording"
"$tool" run --release "$(dirname "$life")/video.rs" life.bin > video.log || { cat video.log; fail "the recording doesn't come back"; }
grep -q 'came back is the same' video.log || fail "the recording isn't compared"
[ $(($(stat -c %s life.bin.packed) * 500)) -lt "$(stat -c %s life.bin)" ] || fail "the recording isn't packed 500 times smaller"

echo "== The example that keeps a world as its seed"
"$tool" run --release "$(dirname "$life")/../world/main.rs" world.bin > world.log || { cat world.log; fail "the world doesn't come back"; }
grep -q 'came back is the same' world.log || fail "the world isn't compared"
[ $(($(stat -c %s world.bin.packed) * 500)) -lt "$(stat -c %s world.bin)" ] || fail "the world isn't packed 500 times smaller"

echo "== The example that follows rays of light"
"$tool" build --release "$(dirname "$life")/../snake/main.rs" -o snake
./snake all.png 96 4 && taskset -c 0 ./snake one.png 96 4
cmp all.png one.png || fail "its picture depends on the number of threads"
python3 -c 'import struct, sys, zlib
png = open("all.png", "rb").read()
at, data = 8, b""
while at < len(png):
    size, name = struct.unpack(">I4s", png[at : at + 8])
    body = png[at + 8 : at + 8 + size]
    assert struct.unpack(">I", png[at + 8 + size : at + 12 + size])[0] == zlib.crc32(name + body), name
    data += body if name == b"IDAT" else b""
    at += 12 + size
pixels = zlib.decompress(data)
assert len(pixels) == 54 * (96 * 3 + 1) and len(set(pixels)) > 100, "not a picture"' || fail "its PNG file is wrong"

echo "== The guide is right."
