"""QR codes: `qr` makes one from any bytes, and `mend` reads one, damaged or not. ISO/IEC 18004, byte mode, up
to 57 dots wide."""

from typing import Optional

# For each level, L, M, Q and H, and each version, 1 to 10: the check bytes in a block, and the blocks.
CHECKS = [
    [7, 10, 15, 20, 26, 18, 20, 24, 30, 18],
    [10, 16, 26, 18, 24, 16, 18, 22, 22, 26],
    [13, 22, 18, 26, 18, 24, 18, 22, 20, 24],
    [17, 28, 22, 16, 22, 28, 26, 26, 24, 28],
]
BLOCKS = [
    [1, 1, 1, 1, 1, 2, 2, 2, 2, 4],
    [1, 1, 1, 2, 2, 4, 4, 4, 5, 5],
    [1, 1, 2, 2, 4, 4, 6, 6, 8, 8],
    [1, 1, 2, 4, 4, 4, 5, 6, 8, 8],
]
# All the bytes that a version has room for, data and checks.
ROOM = [26, 44, 70, 100, 134, 172, 196, 242, 292, 346]


def double(a: int) -> int:
    """Times x, in the field of 256 numbers that the check bytes are worked out in."""
    return (a * 2) ^ (0x11D if a >= 128 else 0)


def times(a: int, b: int) -> int:
    out = 0
    for i in range(7, -1, -1):
        out = double(out) ^ (b if a >> i & 1 else 0)
    return out


def generator(count: int) -> list[int]:
    """The polynomial whose roots are the first `count` powers of 2, without its leading 1."""
    out = [0] * (count - 1) + [1]
    root = 1
    for _ in range(count):
        for i in range(count):
            out[i] = times(out[i], root) ^ (out[i + 1] if i + 1 < count else 0)
        root = double(root)
    return out


def checks(data: list[int], count: int) -> list[int]:
    """The remainder of the data divided by the generator: its check bytes."""
    by = generator(count)
    out = [0] * count
    for byte in data:
        factor = byte ^ out[0]
        out = out[1:] + [0]
        for i in range(count):
            out[i] ^= times(by[i], factor)
    return out


def middles(version: int) -> list[int]:
    """The rows and columns with the middles of the small squares."""
    size = 17 + 4 * version
    if version == 1:
        return []
    return [6, size - 7] if version < 7 else [6, size // 2, size - 7]


def ring(dx: int, dy: int) -> int:
    return max(abs(dx), abs(dy))


def fixed(version: int, x: int, y: int) -> Optional[bool]:
    """The color of a dot that is the same whatever the text, or None if it holds a bit of it.
    Dots of the format and the version count as fixed, and are light here."""
    size = 17 + 4 * version
    for cx, cy in [(3, 3), (size - 4, 3), (3, size - 4)]:
        if ring(x - cx, y - cy) <= 4:
            return ring(x - cx, y - cy) not in (2, 4)
    for cx in middles(version):
        for cy in middles(version):
            corner = (cx, cy) in [(6, 6), (6, size - 7), (size - 7, 6)]
            if not corner and ring(x - cx, y - cy) <= 2:
                return ring(x - cx, y - cy) != 1
    if x == 6 or y == 6:
        return (x + y) % 2 == 0
    if (y == 8 and (x < 9 or x >= size - 8)) or (x == 8 and (y < 9 or y >= size - 8)):
        return False
    if version >= 7 and ((x < 6 and y >= size - 11) or (y < 6 and x >= size - 11)):
        return False
    return None


def masked(mask: int, x: int, y: int) -> bool:
    return [
        (x + y) % 2,
        y % 2,
        x % 3,
        (x + y) % 3,
        (x // 3 + y // 2) % 2,
        x * y % 2 + x * y % 3,
        (x * y % 2 + x * y % 3) % 2,
        ((x + y) % 2 + x * y % 3) % 2,
    ][mask] == 0


def remainder(value: int, by: int, bits: int) -> int:
    """`value` with `bits` check bits after it."""
    left = value << bits
    for i in range(value.bit_length() - 1, -1, -1):
        if left >> (i + bits) & 1:
            left ^= by << i
    return value << bits | left


def walk(size: int) -> list[tuple[int, int]]:
    """The dots in the order that bits go into them: up and down in columns two wide, from the right."""
    out = []
    for i in range(size * (size - 1)):
        column, row = i // (2 * size), i % (2 * size) // 2
        x = size - 1 - 2 * column - i % 2
        out.append((x if x > 6 else x - 1, row if column % 2 else size - 1 - row))
    return out


def split(version: int, level: int) -> list[int]:
    """How many data bytes each block has: the last ones can have one more."""
    blocks = BLOCKS[level][version - 1]
    room = ROOM[version - 1]
    each = CHECKS[level][version - 1]
    return [(room // blocks) - each + (1 if b >= blocks - room % blocks else 0) for b in range(blocks)]


def codewords(text: bytes, version: int, level: int) -> list[int]:
    """The bytes in the order that they go into the picture, or none if the text doesn't fit."""
    lengths = split(version, level)
    total = sum(lengths)
    head = [4, len(text) >> 4 & 15, len(text) & 15] if version < 10 else [4] + [len(text) >> k & 15 for k in (12, 8, 4, 0)]
    halves = head + [half for byte in text for half in (byte >> 4, byte & 15)] + [0]
    if len(halves) > 2 * total:
        return []
    data = [halves[i] << 4 | halves[i + 1] for i in range(0, len(halves), 2)]
    data += [(0xEC, 0x11)[i % 2] for i in range(total - len(data))]
    blocks, at = [], 0
    for length in lengths:
        blocks.append(data[at : at + length])
        at += length
    after = [checks(block, CHECKS[level][version - 1]) for block in blocks]
    out = [block[i] for i in range(max(lengths)) for block in blocks if i < len(block)]
    return out + [block[i] for i in range(len(after[0])) for block in after]


def format_place(size: int, i: int) -> list[tuple[int, int]]:
    """The two dots that hold bit `i` of the format."""
    first = (8, i) if i < 6 else (8, i + 1) if i < 8 else (7, 8) if i == 8 else (14 - i, 8)
    return [first, (size - 1 - i, 8) if i < 8 else (8, size - 15 + i)]


def drawn(version: int, level: int, mask: int, words: list[int]) -> list[int]:
    """The picture, row after row: 1 for each dark dot."""
    size = 17 + 4 * version
    dots = [1 if fixed(version, x, y) else 0 for y in range(size) for x in range(size)]
    free = [(x, y) for x, y in walk(size) if fixed(version, x, y) is None]
    for i, (x, y) in enumerate(free):
        bit = words[i // 8] >> (7 - i % 8) & 1 if i < 8 * len(words) else 0
        dots[y * size + x] = bit ^ masked(mask, x, y)
    form = remainder((level ^ 1) << 3 | mask, 0x537, 10) ^ 0x5412
    for i in range(15):
        for x, y in format_place(size, i):
            dots[y * size + x] = form >> i & 1
    dots[(size - 8) * size + 8] = 1
    if version >= 7:
        number = remainder(version, 0x1F25, 12)
        for i in range(18):
            a, b = size - 11 + i % 3, i // 3
            dots[b * size + a] = dots[a * size + b] = number >> i & 1
    return dots


def penalty(dots: list[int], size: int) -> int:
    """How hard a picture is to read: long runs, squares, look-alikes of the corners, and too much of one color."""
    total = 0
    rows = [dots[y * size : (y + 1) * size] for y in range(size)]
    for line in rows + [list(column) for column in zip(*rows)]:
        run = 1
        for i in range(1, size + 1):
            if i < size and line[i] == line[i - 1]:
                run += 1
            else:
                total += run - 2 if run >= 5 else 0
                run = 1
        for i in range(size - 10):
            if line[i : i + 11] in ([1, 0, 1, 1, 1, 0, 1, 0, 0, 0, 0], [0, 0, 0, 0, 1, 0, 1, 1, 1, 0, 1]):
                total += 40
    for y in range(size - 1):
        for x in range(size - 1):
            if rows[y][x] == rows[y][x + 1] == rows[y + 1][x] == rows[y + 1][x + 1]:
                total += 3
    return total + abs(20 * sum(dots) - 10 * size * size) // (size * size) * 10


def qr(text: bytes, level: int) -> Optional[bytes]:
    """The smallest QR code that holds the text, row after row, 1 for each dark dot. The level, 0 to 3, says how
    much of it can get lost. None if there is no such level or the text is too long."""
    if level > 3:
        return None
    for version in range(1, 11):
        words = codewords(text, version, level)
        if words:
            pictures = [drawn(version, level, mask, words) for mask in range(8)]
            return bytes(min(pictures, key=lambda dots: penalty(dots, 17 + 4 * version)))
    return None


# Reading a damaged one. The check bytes are worked with as in every textbook: Berlekamp and Massey's method finds
# a polynomial with a zero for each wrong byte, and Forney's formula how wrong it is.

POWERS = [1]
for _ in range(254):
    POWERS.append(double(POWERS[-1]))
LOGS = {power: i for i, power in enumerate(POWERS)}


def product(a: int, b: int) -> int:
    return POWERS[(LOGS[a] + LOGS[b]) % 255] if a and b else 0


def inverse(a: int) -> int:
    return POWERS[-LOGS[a] % 255]


def value(coefficients: list[int], x: int) -> int:
    """A polynomial's value, the lowest coefficient first."""
    out = 0
    for c in reversed(coefficients):
        out = product(out, x) ^ c
    return out


def corrected(block: list[int], count: int) -> Optional[list[int]]:
    """A block without its errors, up to half as many as it has check bytes."""
    sums = [value(block[::-1], POWERS[k]) for k in range(count)]
    locator, before, size, shift, last = [1], [1], 0, 1, 1
    for n in range(count):
        gap = 0
        for i in range(min(len(locator), n + 1)):
            gap ^= product(locator[i], sums[n - i])
        if gap == 0:
            shift += 1
            continue
        factor = product(gap, inverse(last))
        by = [0] * shift + [product(factor, c) for c in before]
        old = locator
        width = max(len(locator), len(by))
        locator = [(old[i] if i < len(old) else 0) ^ (by[i] if i < len(by) else 0) for i in range(width)]
        if 2 * size <= n:
            before, size, shift, last = old, n + 1 - size, 1, gap
        else:
            shift += 1
    if size > count // 2:
        return None
    top = [0] * count
    for i, a in enumerate(locator):
        for k in range(count - i):
            top[i + k] ^= product(a, sums[k])
    slope = [c if i % 2 == 0 else 0 for i, c in enumerate(locator[1:])]
    out = list(block)
    for i in range(len(block)):
        x = POWERS[len(block) - 1 - i]
        if value(locator, inverse(x)) == 0:
            by = value(slope, inverse(x))
            if by == 0:
                return None
            out[i] ^= product(x, product(value(top[:size], inverse(x)), inverse(by)))
    return out if all(value(out[::-1], POWERS[k]) == 0 for k in range(count)) else None


def mend(picture: bytes) -> Optional[bytes]:
    """The text in a QR code, row after row, 1 for each dark dot, although some of it is damaged: up to 6 of the 30
    dots that say the level and the mask, and in each block half as many bytes as it has check bytes. The other dots
    that are the same whatever the text don't matter at all. None if there is no such code."""
    size = next((s for s in range(21, 58, 4) if s * s == len(picture)), 0)
    if size == 0:
        return None
    version = (size - 17) // 4
    dots = [1 if dot else 0 for dot in picture]
    for level in range(4):
        for mask in range(8):
            form = remainder((level ^ 1) << 3 | mask, 0x537, 10) ^ 0x5412
            places = [(i, x, y) for i in range(15) for x, y in format_place(size, i)]
            if sum(dots[y * size + x] != form >> i & 1 for i, x, y in places) <= 6:
                return text_in(dots, version, level, mask)
    return None


def text_in(dots: list[int], version: int, level: int, mask: int) -> Optional[bytes]:
    size = 17 + 4 * version
    free = [(x, y) for x, y in walk(size) if fixed(version, x, y) is None]
    bits = [dots[y * size + x] ^ masked(mask, x, y) for x, y in free]
    words = [int("".join(map(str, bits[8 * k : 8 * k + 8])), 2) for k in range(ROOM[version - 1])]
    lengths, count = split(version, level), CHECKS[level][version - 1]
    blocks: list[list[int]] = [[] for _ in lengths]
    turns = [b for i in range(max(lengths)) for b in range(len(lengths)) if i < lengths[b]]
    turns += [b for _ in range(count) for b in range(len(lengths))]
    for b, word in zip(turns, words):
        blocks[b].append(word)
    data: list[int] = []
    for length, block in zip(lengths, blocks):
        right = corrected(block, count)
        if right is None:
            return None
        data += right[:length]
    halves = [half for byte in data for half in (byte >> 4, byte & 15)]
    first = 3 if version < 10 else 5
    long = int("".join(f"{h:x}" for h in halves[1:first]), 16)
    if halves[0] != 4 or first + 2 * long >= len(halves):
        return None
    return bytes(halves[first + 2 * i] << 4 | halves[first + 2 * i + 1] for i in range(long))
