#!/usr/bin/env python3
"""Makes the pictures in this folder from real runs of the examples.

    python3 examples/media/make.py RATTLE_ANYTHING [life|gate|...]

It needs Pillow, Bazel, Go and Rattle (`rattle-anything toolchain install`). Every line of terminal
output shown is what the command printed. Long lines are cut, which `...` marks, the colours are
added, and the waits are shortened.
"""

import io
import json
import lzma
import math
import os
import re
import shutil
import subprocess
import sys
import tempfile
import textwrap
from pathlib import Path

from PIL import Image, ImageColor, ImageDraw, ImageFont

HERE = Path(__file__).resolve().parent
EXAMPLES = HERE.parent
FONTS = [
    "/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-{}.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSansMono{}.ttf",
]

INK, DIM, BACK, BAR = "#d8dee9", "#7d8799", "#12141f", "#1d2030"
GREEN, RED, YELLOW, BLUE = "#8fd18a", "#ff7a7a", "#ffd666", "#82aaff"
BUTTONS = ("#ff5f57", "#febc2e", "#28c840")


def font(size, bold=False):
    for pattern, names in zip(FONTS, [("Regular", "Bold"), ("", "-Bold")]):
        path = pattern.format(names[bold])
        if os.path.exists(path):
            # The basic layout has no ligatures, so `==` stays two characters.
            return ImageFont.truetype(path, size, layout_engine=ImageFont.Layout.BASIC)
    sys.exit("install JetBrains Mono or DejaVu Sans Mono")


def scene_palette(frames):
    """The colours of a few frames, for a whole clip, so that nothing flickers."""
    sample = Image.new("RGB", (frames[0].width, frames[0].height * 3))
    for k, f in enumerate((frames[0], frames[len(frames) // 2], frames[-1])):
        sample.paste(f, (0, k * f.height))
    return sample.quantize(64, method=Image.Quantize.MEDIANCUT)


def wide_palette(frames):
    """The same, with as many colours as there can be, for pictures with many."""
    sample = Image.new("RGB", (frames[0].width, frames[0].height * len(frames)))
    for k, f in enumerate(frames):
        sample.paste(f, (0, k * f.height))
    return sample.quantize(200, method=Image.Quantize.MEDIANCUT)


def text_palette():
    """Each colour of the terminal, in steps from the background, for smooth letters."""
    back = ImageColor.getrgb(BACK)
    colours = [ImageColor.getrgb(BAR), *map(ImageColor.getrgb, BUTTONS)]
    for ink in (INK, DIM, GREEN, RED, YELLOW, BLUE):
        for step in range(1, 9):
            colours.append(tuple(b + (i - b) * step // 8 for i, b in zip(ImageColor.getrgb(ink), back)))
    palette = Image.new("P", (1, 1))
    palette.putpalette([c for colour in [back, *colours] for c in colour])
    return palette


def save_gif(path, frames, times, palette):
    flat = [f.quantize(palette=palette, dither=Image.Dither.NONE) for f in frames]
    flat[0].save(path, save_all=True, append_images=flat[1:], duration=times, loop=0, optimize=False, disposal=1)
    print(f"{path.name}: {len(frames)} frames, {sum(times) / 1000:.1f} s, {path.stat().st_size // 1024} KB")


# The Game of Life.


def boards(tool, program, generations, side):
    p = subprocess.run(
        [tool, "run", "--release", program, "--ppm", str(generations), str(side)],
        check=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
    )
    return ppm(p.stdout)


def ppm(out):
    """The pictures in a stream of them."""
    frames = []
    while out:
        _, size, _, _ = out.split(b"\n", 3)
        w, h = map(int, size.split())
        start = len(b"P6\n" + size + b"\n255\n")
        frames.append(Image.frombytes("RGB", (w, h), out[start : start + w * h * 3]))
        out = out[start + w * h * 3 :]
    return frames


def life(tool, work):
    frames = boards(tool, EXAMPLES / "life/main.rs", 121, 10)
    assert frames[60].tobytes() == frames[120].tobytes(), "the scene no longer repeats"
    save_gif(HERE / "life.gif", frames[60:120], [80] * 60, scene_palette(frames))


def forget_edges(source):
    """The port with a bug: it forgets that a row ends."""
    for old, new in (("if x > 0 {", "if i > 0 {"), ("if x + 1 < width && i < cells.len() {", "if i < cells.len() {")):
        assert source.count(old) == 1, old
        source = source.replace(old, new)
    return source


def edge_bug(tool, work):
    folder = work / "bug"
    folder.mkdir()
    shutil.copy(EXAMPLES / "life/main.rs", folder)
    port = (EXAMPLES / "ports/life-rt/src/lib.rt").read_text()
    (folder / "life.rt").write_text(forget_edges(port))
    side, first, last = 6, 60, 200
    right = boards(tool, EXAMPLES / "life/main.rs", last, side)[first:]
    wrong = boards(tool, folder / "main.rs", last, side)[first:]
    w, h = right[0].size
    gap, top = 12, 34
    label = font(17, bold=True)
    frames = []
    for a, b in zip(right, wrong):
        f = Image.new("RGB", (w * 2 + gap * 3, h + top + gap), BACK)
        d = ImageDraw.Draw(f)
        d.text((gap, 7), "The proved port", GREEN, label)
        d.text((gap * 2 + w, 7), "A bug: rows don't end. Refused.", RED, label)
        f.paste(a, (gap, top))
        f.paste(b, (gap * 2 + w, top))
        frames.append(f)
    save_gif(HERE / "edge-bug.gif", frames, [70] * (len(frames) - 1) + [1500], scene_palette(frames))


def race(tool, work):
    """In real time: run it on a quiet machine."""
    program = work / "race"
    run(tool, "build", "--release", EXAMPLES / "life/race.rs", "-o", program)
    p = subprocess.run([program, "--ppm", "8"], check=True, capture_output=True)
    lines = p.stderr.decode().splitlines()
    assert lines[-1].endswith("the boards are the same."), lines[-1]
    label, small = font(16, bold=True), font(14)
    w, h = 256, 256
    gap, top, bottom = 16, 34, 32
    frames = []
    # Every second picture of the 20 a second.
    for picture, line in list(zip(ppm(p.stdout), lines))[1::2]:
        f = Image.new("RGB", (w * 2 + gap * 3, top + h + bottom), "#0d0e18")
        f.paste(picture, (gap, top))
        d = ImageDraw.Draw(f)
        numbers = line.split()
        for k, name in enumerate(("One cell at a time", "256 cells at a time")):
            x = gap + k * (w + gap)
            d.text((x, 7), name, (INK, YELLOW)[k], label)
            generation, speed = numbers[2 * k : 2 * k + 2]
            d.text((x, top + h + 7), f"generation {generation}, {float(speed):.0f} a second", (DIM, INK)[k], small)
        frames.append(f)
    print(lines[-1])
    save_gif(HERE / "race.gif", frames, [100] * (len(frames) - 1) + [2500], scene_palette(frames))


def packed(tool, work):
    program = work / "video"
    run(tool, "build", "--release", EXAMPLES / "life/video.rs", "-o", program)
    p = subprocess.run([program, "--ppm", "4"], check=True, capture_output=True)
    numbers = [tuple(map(int, line.split())) for line in p.stderr.decode().splitlines()]
    run(program, work / "life.bin")
    best = len(lzma.compress((work / "life.bin").read_bytes(), preset=9))
    label, small = font(16, bold=True), font(14)
    w, h = 256, 256
    gap, top, bottom = 16, 34, 32
    frames = []
    for picture, (raw, size) in zip(ppm(p.stdout), numbers):
        f = Image.new("RGB", (w * 2 + gap * 3, top + h + bottom), "#0d0e18")
        f.paste(picture, (gap, top))
        d = ImageDraw.Draw(f)
        for k, (name, line) in enumerate(
            (("The recording", f"{raw / 1e6:.1f} MB"), ("What isn't predicted", f"packed: {size / 1e3:.1f} KB"))
        ):
            x = gap + k * (w + gap)
            d.text((x, 7), name, (YELLOW, BLUE)[k], label)
            d.text((x, top + h + 7), line, INK, small)
        frames.append(f)
    # How a general compressor does, on the last picture.
    d.text((gap * 2 + w + 142, top + h + 7), f"xz: {best / 1e3:.0f} KB", DIM, small)
    print(f"{numbers[-1][0]} bytes, packed {numbers[-1][1]}, xz -9 {best}")
    save_gif(HERE / "packed.gif", frames, [90] * (len(frames) - 1) + [3000], scene_palette(frames))


def seed(tool, work):
    program = work / "grow"
    run(tool, "build", "--release", EXAMPLES / "world/main.rs", "-o", program)
    p = subprocess.run([program, "--ppm", "90"], check=True, capture_output=True)
    sizes = [int(line) for line in p.stderr.split()]
    run(program, work / "world.bin")
    raw = (work / "world.bin").read_bytes()
    best = len(lzma.compress(raw, preset=9))
    big, label = font(22, bold=True), font(14)
    frames = []
    for picture, size in zip(ppm(p.stdout), sizes):
        f = picture.resize((picture.width * 5 // 8, picture.height * 5 // 8), Image.Resampling.LANCZOS)
        d = ImageDraw.Draw(f)
        d.text((14, 12), "The file", DIM, label)
        d.text((14, 30), f"{size:,} bytes", YELLOW, big)
        frames.append(f)
    # What the whole world takes, on the last picture.
    d.text((14, 398), f"the world: {len(raw):,} bytes", INK, label)
    d.text((14, 418), f"with xz: {best:,}", DIM, label)
    print(f"{len(raw)} bytes, packed {sizes[0]} untouched and {sizes[-1]} built on, xz -9 {best}")
    save_gif(HERE / "world.gif", frames, [70] * (len(frames) - 1) + [3500], scene_palette([frames[0], *frames[-2:]]))


# The terminal.


class Terminal:
    def __init__(self, columns, rows, size=17, diffs=True):
        self.diffs = diffs
        self.columns, self.rows = columns, rows
        self.font, self.bold = font(size), font(size, bold=True)
        self.cell = self.font.getlength("M")
        self.line = int(size * 1.45)
        self.lines, self.frames, self.times = [], [], []

    def paint(self, text):
        """A line's parts, with their colours."""
        if text.startswith("$ "):
            return [("$ ", BLUE, True), (text[2:], INK, True)]
        if text.startswith("# "):
            return [(text, YELLOW, False)]
        for word, colour in (("pass", GREEN), ("FAIL", RED), ("Gate passed", GREEN), ("Gate not passed", RED)):
            if text.startswith(word):
                return [(word, colour, True), (text[len(word) :], INK, False)]
        if text.startswith("## "):
            return [(text, INK, True)]
        if not self.diffs and text.startswith("- "):
            return [(text, INK, False)]
        if text.startswith("+"):
            return [(text, RED, False)]
        if text.startswith("-"):
            return [(text, GREEN, False)]
        return [(text, DIM if text.startswith(" ") or text == "..." else INK, False)]

    def draw(self, cursor=False):
        pad, bar = 16, 30
        image = Image.new("RGB", (int(self.columns * self.cell) + pad * 2, bar + self.rows * self.line + pad * 2), BACK)
        d = ImageDraw.Draw(image)
        d.rectangle((0, 0, image.width, bar), BAR)
        for k, c in enumerate(BUTTONS):
            d.ellipse((14 + k * 20, 10, 25 + k * 20, 21), c)
        y = bar + pad
        for text in self.lines[-self.rows :]:
            x = pad
            for part, colour, bold in self.paint(text):
                d.text((x, y), part, colour, self.bold if bold else self.font)
                x += len(part) * self.cell
            if cursor and text is self.lines[-1]:
                d.rectangle((x + 1, y + 2, x + self.cell, y + self.line - 5), INK)
            y += self.line
        return image

    def show(self, ms, cursor=False):
        self.frames.append(self.draw(cursor))
        self.times.append(ms)

    def add(self, text):
        self.lines.append(text if len(text) <= self.columns else text[: self.columns - 3] + "...")

    def type(self, text):
        self.lines.append(text[:2])
        self.show(300, True)
        for k in range(2, len(text), 3):
            self.lines[-1] = text[: k + 3]
            self.show(40, True)
        self.show(350, True)

    def print(self, lines, ms=70):
        for text in lines:
            self.add(text)
            self.show(ms)

    def clear(self):
        self.lines = []


def run(tool, *args, status=0):
    p = subprocess.run([tool, *map(str, args)], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    assert p.returncode == status, p.stdout
    return p.stdout.rstrip().splitlines()


def gate(tool, work):
    port = work / "examples/ports/life-rt"
    code = port / "src/lib.rt"
    right = code.read_text()
    here = "    let x = i % width;\n"
    bug = ["    if width == 4099 {", "        return 0;", "    }"]
    assert right.count(here) == 1
    t = Terminal(76, 27)

    code.write_text(right.replace(here, "\n".join(bug) + "\n" + here))
    t.type("# Python's Game of Life in Rattle, with a bug that no test would try:")
    t.print(["+" + b for b in bug] + [""], 120)
    t.show(1600)
    t.type("$ rattle-anything gate examples/ports/life-rt")
    refused = run(tool, "gate", port, "--runner", "rattle", status=1)
    assert any(l.startswith("pass  held-out") for l in refused) and any(l.startswith("FAIL  proofs") for l in refused)
    t.print(refused)
    t.show(1200)
    t.print([""])
    t.type("# Every test passed. The proof found it.")
    t.show(4500)

    t.clear()
    code.write_text(right)
    t.type("# Without the bug:")
    t.type("$ rattle-anything gate examples/ports/life-rt")
    passed = run(tool, "gate", port, "--runner", "rattle")
    assert passed[-1].startswith("Gate passed")
    t.print(passed)
    t.show(5000)
    save_gif(HERE / "gate.gif", t.frames, t.times, text_palette())


def museum(tool, work):
    port = work / "examples/ports/museum-rt"
    code = port / "src/lib.rt"
    right = code.read_text()
    t = Terminal(84, 14)
    for name, title, meaning in (
        ("binary-search", "Java's binary search, wrong for nine years", "The sum has to fit in 32 bits."),
        ("heartbleed", "Heartbleed, 2014: how much was sent? Believe whoever sent it", "Those bytes have to be there."),
        ("zune", "The Zune, 31 December 2008: day 366 never ends", "Each turn has to leave fewer days."),
        ("goto-fail", "Apple's goto fail, 2014: OK before the last check", "OK has to mean that all four checks passed."),
    ):
        diff = EXAMPLES / f"museum/bugs/{name}.diff"
        subprocess.run(["patch", "-s", "-p1", "-i", diff], cwd=port, check=True)
        t.clear()
        t.type(f"# {title}")
        t.print([l for l in diff.read_text().splitlines()[3:] if l[:1] in "+-"], 120)
        t.show(1500)
        t.print([""])
        t.type("$ rattle-anything goals examples/ports/museum-rt")
        said = run(tool, "goals", port, status=1)
        t.print([*said[: said.index("")], ""], 250)
        t.type(f"# {meaning}")
        t.show(4000)
        code.write_text(right)
    t.clear()
    t.type("# And written the right way:")
    t.type("$ rattle-anything goals examples/ports/museum-rt")
    t.print(run(tool, "goals", port), 250)
    t.show(3000)
    save_gif(HERE / "museum.gif", t.frames, t.times, text_palette())


def still(tool, name, command, lines):
    t = Terminal(max(76, *map(len, lines)), len(lines) + 1, diffs=False)
    t.add("$ rattle-anything " + command)
    for l in lines:
        t.add(l)
    path = HERE / f"{name}.png"
    t.draw().quantize(palette=text_palette(), dither=Image.Dither.NONE).save(path, optimize=True)
    print(f"{path.name}: {path.stat().st_size // 1024} KB")


def utf8(tool, work):
    lines = run(tool, "gate", work / "examples/ports/utf8-rt", "--runner", "rattle")
    still(tool, "utf8", "gate examples/ports/utf8-rt", lines)


def bugs(tool, work):
    port = work / "average-rt"
    run(tool, "bridge", EXAMPLES / "originals/average.c", "average", "--out", port)
    lines = run(tool, "bugs", port)
    still(tool, "bugs", "bugs rattle/average-rt", lines[: lines.index("## What should the port do there?")])


def stress(tool, work):
    port, from_ = work / "zeros-rt", EXAMPLES / "stress"
    sig = "fn zeros(xs: &[u8]) -> usize"
    run(tool, "bridge", from_ / "zeros.py", "zeros", "--sig", sig, "--level", "correct", "--out", port)
    shutil.copy(from_ / "zeros.rt", port / "src/lib.rt")
    for name, to in (("specs", "specs/Lib.antt"), ("invariants", "proofs/Invariants.antt")):
        with open(port / to, "a") as f:
            f.write((from_ / f"zeros-{name}.antt").read_text())
    lines = run(tool, "stress", port)
    end = next(i for i, l in enumerate(lines) if l.startswith("The usual cause")) - 1
    lines = [part for l in lines[:end] for part in textwrap.wrap(l, 100) or [""]]
    still(tool, "stress", "stress rattle/zeros-rt", lines)


def qr_picture(tool, program, scale, *options):
    """The code of this project's address, and what the program says. At level M it gets mask 7."""
    address = "https://github.com/spenservalerga/Rattle-Anything/"
    p = subprocess.run(
        [tool, "run", "--release", program, address, *(options or ["M"]), "--pgm", str(scale)],
        check=True,
        capture_output=True,
    )
    return Image.open(io.BytesIO(p.stdout)).convert("RGB"), p.stderr.decode()


def side_by_side(path, *codes, colours=32):
    """Two pictures side by side, each with a color, a title and a line."""
    w, h = codes[0][0].size
    gap, top = 16, 64
    f = Image.new("RGB", (w * 2 + gap * 3, h + top + gap), BACK)
    d = ImageDraw.Draw(f)
    for i, (picture, colour, title, line) in enumerate(codes):
        x = gap + i * (w + gap)
        d.text((x, 9), title, colour, font(18, bold=True))
        d.text((x, 35), line, INK, font(15))
        f.paste(picture, (x, top))
    f.quantize(colours, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE).save(path, optimize=True)
    print(f"{path.name}: {path.stat().st_size // 1024} KB")


def qr(tool, work):
    folder = work / "typo"
    folder.mkdir()
    shutil.copy(EXAMPLES / "qr/main.rs", folder)
    port = (EXAMPLES / "ports/qr-rt/src/lib.rt").read_text()
    assert port.count("0x4AA0") == 1
    (folder / "qr.rt").write_text(port.replace("0x4AA0", "0x4A0A"))
    (right, _), (wrong, _) = (qr_picture(tool, p, 9) for p in (EXAMPLES / "qr/main.rs", folder / "main.rs"))
    side_by_side(
        HERE / "qr.png",
        (right, GREEN, "The proved port", "Every text reads back as it was."),
        (wrong, RED, "0x4AA0 became 0x4A0A", "Can't be read. Refused."),
    )


def torn(tool, work):
    whole, _ = qr_picture(tool, EXAMPLES / "qr/main.rs", 8, "H")
    hole, said = qr_picture(tool, EXAMPLES / "qr/main.rs", 8, "H", "--hole")
    gone, dots = map(int, re.search(r"(\d+) of (\d+) dots are gone", said).groups())
    side_by_side(
        HERE / "torn.png",
        (whole, GREEN, "The proved port made it", "Every text reads back as it was."),
        (hole, GREEN, f"{gone} of its {dots:,} dots are gone", "It still reads. That is proved too."),
    )


def qoi(tool, work):
    """The island through the proved port, and through one that writes a run of 63 pixels, which means something else."""
    run(tool, "build", "--release", EXAMPLES / "world/main.rs", "-o", work / "grow")
    p = subprocess.run([work / "grow", "--ppm", "90"], check=True, capture_output=True)
    island = ppm(p.stdout)[-1]
    island = island.resize((island.width // 2, island.height // 2), Image.Resampling.LANCZOS)
    island.save(work / "island.ppm")
    folder = work / "off-by-one"
    folder.mkdir()
    shutil.copy(EXAMPLES / "qoi/main.rs", folder)
    port = (EXAMPLES / "ports/qoi-rt/src/lib.rt").read_text()
    assert port.count("if run == 62 ") == 1
    (folder / "qoi.rt").write_text(port.replace("if run == 62 ", "if run == 63 "))
    seen = []
    for name, program in (("right", EXAMPLES / "qoi/main.rs"), ("wrong", folder / "main.rs")):
        run(tool, "run", "--release", program, work / "island.ppm", work / f"{name}.qoi")
        run(tool, "run", "--release", EXAMPLES / "qoi/main.rs", work / f"{name}.qoi", work / f"{name}.ppm")
        seen.append(Image.open(work / f"{name}.ppm").convert("RGB"))
    assert seen[0].tobytes() == island.tobytes()
    raw, packed = len(island.tobytes()), (work / "right.qoi").stat().st_size
    side_by_side(
        HERE / "qoi.png",
        (seen[0], GREEN, "The proved port", f"{raw:,} bytes in {packed:,}. Every one came back."),
        (seen[1], RED, "62 became 63 in one line", "Still a picture, but not this one. Refused."),
        colours=200,
    )


def primes(tool, work):
    """Every try to make the prime counter faster, as `improve` logged it."""
    log = EXAMPLES / "ports/primes-rt/versions/log.jsonl"
    tries = [json.loads(line) for line in log.read_text().splitlines()]
    why = {
        "recorded": "wrong answers",
        "proofs": "passes every test, but its proof fails",
        "held-out": "crashes on a large number",
    }
    w, row, top, left, right = 1120, 74, 118, 500, 1010
    foot = top + row * len(tries)
    f = Image.new("RGB", (w, foot + 58), BACK)
    d = ImageDraw.Draw(f)
    first, last = (next(t["seconds"] for t in order if t["kept"]) for order in (tries, tries[::-1]))
    d.text((28, 18), f"Counting the primes up to {tries[0]['at'][0]:,}, rewritten by an AI", INK, font(24, bold=True))
    said = f"{round(first / last / 1e5) / 10} million times as fast, and every version that was kept is proved."
    d.text((28, 56), said, INK, font(18))

    # Seconds on a scale where each step is ten times faster, from 100 s to 0.1 µs.
    def at(seconds):
        return left + (right - left) * (2 - math.log10(seconds)) / 9

    for seconds, name in ((10, "10 s"), (1e-1, "0.1 s"), (1e-3, "1 ms"), (1e-5, "10 µs"), (1e-7, "0.1 µs")):
        d.line((at(seconds), top - 8, at(seconds), foot), "#2b2f45", 1)
        d.text((at(seconds), foot + 8), name, DIM, font(15), anchor="ma")
    d.text((28, foot + 8), "Time for one count. Right is faster.", DIM, font(15))

    path = []
    for i, t in enumerate(tries):
        if t["kept"]:
            y = top + row * i + row // 2 - 6
            path += [(path[-1][0], y)] if path else []
            path.append((at(t["seconds"]), y))
    d.line([*path, (path[-1][0], foot)], GREEN, 2)
    for i, t in enumerate(tries):
        y = top + row * i + row // 2 - 6
        d.text((66, y - 22), t["note"], INK, font(17, bold=True))
        d.text((66, y + 2), "kept: proved" if t["kept"] else "refused: " + why[t["why"]], DIM, font(15))
        for x in [34] + ([at(t["seconds"])] if t["seconds"] else []):
            if t["kept"]:
                d.ellipse((x - 8, y - 8, x + 8, y + 8), GREEN, BACK, 2)
            else:
                for way in (1, -1):
                    d.line((x - 7, y - 7 * way, x + 7, y + 7 * way), RED, 4)
        if t["seconds"]:
            # Beside the mark, on the side that the green line leaves free.
            d.text((at(t["seconds"]) + 16, y - 24), human(t["seconds"]), INK, font(17))
    f.quantize(48, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE).save(HERE / "primes.png", optimize=True)
    print(f"primes.png: {(HERE / 'primes.png').stat().st_size // 1024} KB")


HOLDS = "It lets a push through only if the ship could still stop."


def ship_frames(tool, work, before, after, name="ship", pilots="1,000", each=2, note=HOLDS):
    """Ships whose pilots want to crash: `before` ticks without the guard and `after` with it, `each` pictures a tick."""
    program = work / name
    run(tool, "build", "--release", EXAMPLES / name / "main.rs", "-o", program)
    p = subprocess.Popen(
        [program, "--ppm", str(before), str(after)], stdout=subprocess.PIPE, stderr=open(work / "crashes", "w")
    )
    w, h, bar = 1280, 720, 150
    title, label, count = font(40, bold=True), font(27), font(56, bold=True)
    for n in range(each * (before + after)):
        head = b"".join(p.stdout.readline() for _ in range(3))
        assert head == b"P6\n1280 720\n255\n", head
        f = Image.new("RGB", (w, h + bar), BACK)
        f.paste(Image.frombytes("RGB", (w, h), p.stdout.read(w * h * 3)), (0, bar))
        d = ImageDraw.Draw(f)
        guarded = n >= each * before
        crashes = int((work / "crashes").read_text().split()[n])
        if guarded:
            d.text((32, 30), "The same pilots, with a proved guard", INK, title)
            d.text((32, 90), note, DIM, label)
        else:
            d.text((32, 30), f"{pilots} pilots who want to crash", INK, title)
            d.text((32, 90), "Nothing holds them back.", DIM, label)
        colour = GREEN if guarded else RED
        text = f"{crashes:,}"
        d.text((w - 32 - count.getlength(text), 24), text, colour, count)
        d.text((w - 32 - label.getlength("crashed"), 94), "crashed", DIM, label)
        yield f
    assert p.wait() == 0


def ship(tool, work):
    # One picture for each tick, small enough for a page.
    frames = [f.resize((480, 326), Image.Resampling.LANCZOS) for f in ship_frames(tool, work, 45, 36)][1::2]
    times = [70] * 44 + [1000] + [70] * 35 + [1500]
    # The cave, and each light in steps from its dark, so that the red of a crash isn't lost among the ships.
    colours = [(24, 21, 34), (34, 29, 48), (44, 36, 62), (59, 48, 80), (69, 56, 92), (110, 90, 134), (148, 122, 176)]
    for light in ((255, 110, 60), (255, 220, 90), (172, 205, 172), (90, 190, 255)):
        colours += [tuple(b + (c - b) * k // 6 for c, b in zip(light, (11, 13, 24))) for k in range(7)]
    for ink in (INK, DIM, GREEN, RED):
        ink, back = ImageColor.getrgb(ink), ImageColor.getrgb(BACK)
        colours += [tuple(b + (c - b) * k // 4 for c, b in zip(ink, back)) for k in range(5)]
    palette = Image.new("P", (1, 1))
    palette.putpalette([c for colour in colours for c in colour])
    save_gif(HERE / "ship.gif", frames, times, palette)


def ship_3d(tool, work):
    # One picture for each tick, since these don't pack well.
    note = "A ship turns green while the guard holds its pilot back."
    frames = [
        f.resize((480, 326), Image.Resampling.LANCZOS)
        for n, f in enumerate(ship_frames(tool, work, 19, 42, "ship-3d", "120", 4, note))
        if n % 4 == 3
    ]
    times = [110] * 18 + [600] + [110] * 41 + [1200]
    save_gif(HERE / "ship-3d.gif", frames, times, wide_palette([frames[k] for k in (0, 5, 12, 20, 40, -1)]))


def leaves(tool, work):
    """The same spray twice: as the leaves fall, and with only those that the proved check lets stay."""
    before, after = 30, 44
    program = work / "leaves"
    run(tool, "build", "--release", EXAMPLES / "leaves/main.rs", "-o", program)
    done = subprocess.run([program, "--ppm", str(before), str(after)], capture_output=True, check=True)
    counts = [int(n) for n in done.stderr.split()]
    w, h, bar, head = 1280, 720, 150, b"P6\n1280 720\n255\n"
    size = len(head) + w * h * 3
    assert len(counts) == before + after and len(done.stdout) == size * len(counts)
    title, label, count = font(40, bold=True), font(27), font(56, bold=True)
    frames = []
    for n, touching in enumerate(counts):
        pixels = done.stdout[n * size + len(head) : (n + 1) * size]
        f = Image.new("RGB", (w, h + bar), BACK)
        f.paste(Image.frombytes("RGB", (w, h), pixels), (0, bar))
        d = ImageDraw.Draw(f)
        checked = n >= before
        name = "The same, with a proved check" if checked else "260 leaves, put there at random"
        note = "A leaf stays only if the check rules out any touch." if checked else "Red ones pass through each other."
        d.text((32, 30), name, INK, title)
        d.text((32, 90), note, DIM, label)
        text = str(touching)
        d.text((w - 32 - count.getlength(text), 24), text, GREEN if checked else RED, count)
        d.text((w - 32 - label.getlength("touching"), 94), "touching", DIM, label)
        frames.append(f.resize((480, 326), Image.Resampling.LANCZOS))
    times = [90] * (before - 1) + [700] + [90] * (after - 1) + [1300]
    save_gif(HERE / "leaves.gif", frames, times, wide_palette([frames[k] for k in (0, 12, 25, 35, 50, -1)]))


def human(seconds):
    for unit, size in (("s", 1), ("ms", 1e-3), ("µs", 1e-6)):
        if seconds >= size:
            return f"{seconds / size:.0f} {unit}" if seconds >= 10 * size else f"{seconds / size:.1f} {unit}"
    return f"{seconds * 1e9:.0f} ns"


def snake(tool, work):
    """Takes about three minutes on four cores."""
    run(tool, "run", "--release", EXAMPLES / "snake/main.rs", work / "snake.png", 1280, 200)
    Image.open(work / "snake.png").save(HERE / "snake.jpg", quality=88, optimize=True)
    print(f"snake.jpg: {(HERE / 'snake.jpg').stat().st_size // 1000} KB")


PICTURES = {
    "life": life,
    "edge-bug": edge_bug,
    "race": race,
    "packed": packed,
    "world": seed,
    "gate": gate,
    "museum": museum,
    "utf8": utf8,
    "bugs": bugs,
    "stress": stress,
    "qr": qr,
    "torn": torn,
    "qoi": qoi,
    "primes": primes,
    "snake": snake,
    "ship": ship,
    "ship-3d": ship_3d,
    "leaves": leaves,
}


def main():
    tool = str(Path(sys.argv[1]).resolve())
    wanted = sys.argv[2:] or list(PICTURES)
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        # A copy, since a build writes this machine's paths into the port's folder.
        shutil.copytree(EXAMPLES, work / "examples", symlinks=True)
        ports = [p for p, w in (("life-rt", "gate"), ("utf8-rt", "utf8"), ("museum-rt", "museum")) if w in wanted]
        try:
            for p in ports:
                run(tool, "bridge", "--refresh", work / "examples/ports" / p)
            for name in wanted:
                PICTURES[name](tool, work)
        finally:
            for p in ports:
                subprocess.run(["bazel", "clean", "--expunge"], cwd=work / "examples/ports" / p, capture_output=True)


main()
