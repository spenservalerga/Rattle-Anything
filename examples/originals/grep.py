"""A small `grep -F`: prints the lines that have a text in them.

    grep.py [-v] TEXT [FILE...]

With no files it reads stdin, and so it does for `-`. With several, each line has its file's name before it. `-v`
prints the lines without the text. It exits with 0 if it printed a line, 1 if not, and 2 if a file couldn't be read.
"""

import errno
import os
import sys

REASONS = {
    errno.ENOENT: b"No such file or directory",
    errno.EACCES: b"Permission denied",
    errno.EISDIR: b"Is a directory",
}


def main(argv: list[bytes]) -> int:
    out, err = sys.stdout.buffer, sys.stderr.buffer
    without = argv[:1] == [b"-v"]
    if without:
        argv = argv[1:]
    if not argv:
        err.write(b"usage: grep [-v] TEXT [FILE...]\n")
        return 2
    text, names = argv[0], argv[1:] or [b"-"]
    found = failed = False
    for name in names:
        try:
            if name == b"-":
                data = sys.stdin.buffer.read()
            else:
                with open(name, "rb") as f:
                    data = f.read()
        except OSError as e:
            reason = REASONS.get(e.errno, b"error %d" % e.errno)
            err.write(b"grep: " + name + b": " + reason + b"\n")
            failed = True
            continue
        lines = data.split(b"\n")
        if lines[-1] == b"":
            lines.pop()
        for line in lines:
            if (text in line) != without:
                found = True
                if len(names) > 1:
                    out.write(name + b":")
                out.write(line + b"\n")
    return 2 if failed else 0 if found else 1


if __name__ == "__main__":
    sys.exit(main([os.fsencode(a) for a in sys.argv[1:]]))
