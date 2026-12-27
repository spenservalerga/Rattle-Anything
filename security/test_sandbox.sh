#!/usr/bin/env bash
# Linux integration checks require working unprivileged user namespaces.
set -euo pipefail
cli=$(realpath "$1")
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/proofs" "$stage/src"
echo original > "$stage/src/port.rs"
echo initial > "$stage/proofs/Lib.antt"
export RA_HOST_SENTINEL=hidden
export RA_NET_NS
RA_NET_NS=$(readlink /proc/self/ns/net)
echo "$RA_NET_NS" > "$stage/host-net"
"$cli" sandbox "$stage" --memory 512 --processes 384 --seconds 30 --writer -- python3 - <<'PY'
import os, resource
from pathlib import Path
assert "RA_HOST_SENTINEL" not in os.environ
assert os.readlink("/proc/self/ns/net") != Path("host-net").read_text().strip()
assert set(os.listdir("/sys/class/net") if Path("/sys/class/net").exists() else []) <= {"lo"}
assert not Path("/etc/passwd").exists()
assert resource.getrlimit(resource.RLIMIT_AS) == (512 << 20,)*2
assert resource.getrlimit(resource.RLIMIT_NPROC) == (384,)*2
assert resource.getrlimit(resource.RLIMIT_CPU) == (30,)*2
for path in ["src/port.rs", "proofs/new.antt", "rattle-anything.json"]:
    try:
        Path(path).write_text("changed")
    except OSError:
        continue
    raise RuntimeError("unexpected writable file " + path)
Path("proofs/Lib.antt").write_text("edited")
PY
test "$(cat "$stage/proofs/Lib.antt")" = edited
test "$(cat "$stage/src/port.rs")" = original
status=0
"$cli" sandbox "$stage" --seconds 1 --writer -- /bin/sleep 30 || status=$?
test "$status" = 124
# Exercise a real Python original and Rust preview inside one disposable MCP session.
cat > "$stage/original.py" <<'PY'
def identity(x: int) -> int:
    return x
PY
tools=()
if [[ -n "${RA_TEST_TOOLS:-}" ]]; then tools=(--tools "$RA_TEST_TOOLS"); fi
"$cli" sandbox "$stage" "${tools[@]}" -- mcp --trusted <<'JSON' | python3 -c '
import json, sys
results = [json.loads(line)["result"] for line in sys.stdin]
assert len(results) == 3 and all(not r["isError"] and "ok" in r["structuredContent"] for r in results), results
assert all(r["structuredContent"]["ok"] for r in results[:2]), results
assert "match" in results[2]["content"][0]["text"], results
'
{"id":1,"method":"tools/call","params":{"name":"bridge","arguments":{"original":"original.py","function":"identity","out":"port"}}}
{"id":2,"method":"tools/call","params":{"name":"record","arguments":{"dir":"port","cases":5}}}
{"id":3,"method":"tools/call","params":{"name":"diff","arguments":{"dir":"port","runner":"preview"}}}
JSON
test ! -e "$stage/port"
