"""A small `wc`: counts the lines, words and bytes on stdin.

    wc.py [-l] [-w] [-c]

With no flags it prints all three. An unknown flag prints usage to stderr and exits with 2.
"""

import sys


def main(argv: list[str]) -> int:
    flags = set()
    for a in argv:
        if a in ("-l", "-w", "-c"):
            flags.add(a)
        else:
            print(f"usage: wc.py [-l] [-w] [-c] (unknown {a!r})", file=sys.stderr)
            return 2
    data = sys.stdin.buffer.read()
    counts = {
        "-l": data.count(b"\n"),
        "-w": len(data.split()),
        "-c": len(data),
    }
    chosen = [f for f in ("-l", "-w", "-c") if f in flags] or ["-l", "-w", "-c"]
    print(" ".join(str(counts[f]) for f in chosen))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
