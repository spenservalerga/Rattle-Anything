"""Keeps a world of blocks in few bytes: the seed its land grows from, and what somebody built on it.

A world is one long list of heights from 0 to 255, row after row, with `across` heights in a row.
"""

import struct

ALL = 2**64 - 1


def corner(seed: int, size: int, x: int, y: int) -> int:
    """A number below 65536 for a corner of a grid, scattered by the seed: the same one every time."""
    n = (seed + size & ALL) ^ (x * 0x9E3779B97F4A7C15 & ALL) ^ (y * 0xC2B2AE3D27D4EB4F & ALL)
    n = (n ^ n >> 30) * 0xBF58476D1CE4E5B9 & ALL
    n = (n ^ n >> 27) * 0x94D049BB133111EB & ALL
    return n >> 48


def ease(t: int) -> int:
    """How much of the next corner to mix in, `t` 256ths of the way to it: slow to start and slow to end."""
    return t * t * (768 - 2 * t) // 65536


def layer(seed: int, size: int, x: int, y: int) -> int:
    """Hills as wide as `size`: a smooth mix of the four corners around a place."""
    left, top = x // size, y // size
    right, down = ease(x % size * (256 // size)), ease(y % size * (256 // size))
    above = corner(seed, size, left, top) * (256 - right) + corner(seed, size, left + 1, top) * right
    below = corner(seed, size, left, top + 1) * (256 - right) + corner(seed, size, left + 1, top + 1) * right
    return above * (256 - down) + below * down


def ground(seed: int, x: int, y: int) -> int:
    """The height of the land that grows from a seed, at one place: seven layers, the widest counting most."""
    total = 0
    for size in (4, 8, 16, 32, 64, 128, 256):
        total = (total + layer(seed, size, x, y)) // 2
    return total >> 24


def built(world: bytes, seed: int, across: int) -> bytes:
    """Each height XORed with the land's own: 0 wherever nobody built. Doing it twice undoes it."""
    return bytes(
        height ^ (ground(seed, i % across, i // across) if across > 0 else ground(seed, i, 0))
        for i, height in enumerate(world)
    )


def gap(changes: bytes, i: int) -> bool:
    """Whether two zeros or more start here. A single one is no longer among the changes than it is alone."""
    return changes[i : i + 2] == bytes(2)


def pack(world: bytes, seed: int, across: int) -> bytes:
    """The world in few bytes: 8 for the seed, 4 for `across`, and what was built.

    There a byte below 64, say k, stands for 2**k zeros. One from 64 on, say 63 + n, has n heights after it.
    """
    changes = built(world, seed, across)
    out = bytearray(struct.pack("<QI", seed, across))
    i = 0
    while i < len(changes):
        start = i
        if gap(changes, i):
            while i < len(changes) and changes[i] == 0:
                i += 1
            zeros = i - start
            while zeros > 0:
                k = zeros.bit_length() - 1
                out.append(k)
                zeros -= 1 << k
        else:
            while i < len(changes) and not gap(changes, i) and i - start < 192:
                i += 1
            out.append(63 + i - start)
            out += changes[start:i]
    return bytes(out)


def unpack(data: bytes, most: int) -> bytes | None:
    """The world, or None for bytes that aren't one, or that hold more than `most` heights."""
    if len(data) < 12:
        return None
    seed, across = struct.unpack("<QI", data[:12])
    changes = bytearray()
    at = 12
    while at < len(data):
        head = data[at]
        at += 1
        if head < 64:
            if len(changes) + (1 << head) > most:
                return None
            changes += bytes(1 << head)
        else:
            if at + head - 63 > len(data):
                return None
            changes += data[at : at + head - 63]
            at += head - 63
    if len(changes) > most:
        return None
    return built(changes, seed, across)


def unpack_short(data: bytes, most: int) -> bytes | None:
    """`unpack` for a small limit: a few bytes can stand for more zeros than any machine has room for."""
    return unpack(data, most)
