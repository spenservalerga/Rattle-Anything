#!/bin/bash
set -euo pipefail
tool=$(realpath "$1")
work=$2
dir="$work/cross"
echo 'def python_map(x): return 255 - x' > "$work/transform.py"
echo 'pub fn rust_map(x: u8) -> u8 { 255u8 - x }' > "$work/transform.rs"
"$tool" bridge "$work/transform.py" python_map --sig 'fn python_map(x: u8) -> u8' --level total --out "$dir"
"$tool" bridge "$work/transform.rs" rust_map --into "$dir" --sig 'fn rust_map(x: u8) -> u8'
"$tool" proof-library --install "$dir"
cat > "$dir/src/lib.rt" <<'LIB'
#![targets("x86_64-linux")]
mod ra_library;

#[total]
pub fn python_map(x: u8) -> u8
    ensures { result ≡ 255 - x }
{
    ra_library::byte_complement(x)
}

#[total]
pub fn rust_map(x: u8) -> u8
    ensures { result ≡ 255 - x }
{
    255u8 - x
}
LIB
"$tool" record "$dir" --cases 32
"$tool" equivalent "$dir" python_map rust_map --originals --json > "$work/pair.json"
python3 - "$work/pair.json" <<'TEST'
import json, sys
with open(sys.argv[1]) as f:
    data=json.load(f)
assert data["ok"] and data["result"]["proved"]
assert data["result"]["comparison"]["matched"]==256
TEST
echo 'def python_map(x): return x' > "$work/transform.py"
if "$tool" equivalent "$dir" python_map rust_map --originals --json > "$work/drift.json"; then
  echo "incorrect original passed"
  exit 1
fi
python3 - "$work/drift.json" <<'TEST'
import json, sys
with open(sys.argv[1]) as f:
    data=json.load(f)
assert not data["ok"] and data["result"]["proved"]
assert "did not match" in data["result"]["comparison"]["error"]
TEST
(cd "$dir" && bazel clean --expunge) > /dev/null 2>&1
