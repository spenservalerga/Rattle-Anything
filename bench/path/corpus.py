"""Generate the same byte paths on every machine, including non-UTF-8 inputs."""
import json
from pathlib import Path

PATHS = [
    b"", b".", b"..", b"/", b"///", b"/..", b".profile", b"a.b/c", b"end.",
    b"a//b/", b"a/../b", b"abc/def/../..", b"a//b/../c", b"../../a/../..",
    b"/../a/./b/..", b"/a//b/../../..", b"foo/..bar//./..", b"../..//./.",
    b"..././..", b"//a./.a.b", b"..//../a//b/c/../../d/.", b"\xff/../\xfe.x",
    b"a/\x00//b", "文/β/.😀".encode(), b"a\\b.c", b"/"*500, b"./a/../"*80,
]
GROUPS = [
    [], [b""], [b"", b"", b""], [b"", b"/", b"foo"], [b"..", b"..", b"abc"],
    [b"a", b"", b"/b/", b"../c"], [b"//", b"..", b".."], [b"abc", b"/"],
    [b"\xff", b".", b"\x00.x"], [b"a", b"b", b"..", b"../c"], PATHS,
]

def write(folder: Path):
    for name, inputs in [("paths", map(list, PATHS)), ("groups", (list(map(list, group)) for group in GROUPS))]:
        (folder / f"{name}.jsonl").write_text("".join(json.dumps([item]) + "\n" for item in inputs))

def patterns(folder: Path):
    pairs = [
        (b"",b""), (b"",b"a"), (b"*", b"a/b"), (b"**", b"abc"), (b"a*b",b"abcb"),
        (b"*a",b"ba/a"), (b"c*",b"d"), (b"a*/b",b"abc/b"), (b"*/?",b"a/\xff"),
        (b"[a-z]",b"d"), (b"[^a-z]",b"d"), (b"[/]",b"/"), (b"?",b"/"), (b"?",b""),
        (b"[\\-]",b"-"), (b"[\\]]", b"]"), (b"[\\", b"a"), (b"[a-",b"a"),
        (b"[a-]",b"c"), (b"[*]",b"*"), (b"[", b""), (b"]",b"]"),
        (b"z*?",b"d"), (b"z*[",b"d"), (b"z*x*",b"a"), (b"[\xff]", b"x"),
        (b"[*-\\]]",b"+"), (b"[]",b""), (b"[-]",b""), (b"[a",b""),
        (b"\\",b""), (b"\\*",b"*"), (b"a\\?b",b"a?b"), (b"*x[",b"abc"),
        (b"[^x]",b"\xc3"), (b"??",b"a/"), (b"*/b",b"a/c"), (b"***?",b"abc"),
        (b"[a-bc-d]",b"d"), ("[α-ω]".encode(),"γ".encode()),
        ("[一-龥]".encode(),"文".encode()), ("[😀]".encode(),"😀".encode()),
        (b"???", "β文😀".encode()), (b"[\xed\xa0\x80]",b""), (b"\xff",b"\xff"),
    ]
    (folder / "patterns.jsonl").write_text("".join(json.dumps([list(a),list(b)]) + "\n" for a,b in pairs))
