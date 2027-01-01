"""Can two leaves of a tree ever touch in the wind?

A leaf is drawn as flat triangles, and one wind moves all of them: a formula with gusts that never repeats. `clear` looks
at two triangles at rest. If it says yes, they never touch, however long the wind blows and however strong it is, up to
full strength. If it says no, it doesn't know.

It needs a direction in which the two lie apart. Anybody may guess that: a bad guess only makes the answer no.

Lengths are whole micrometres from the foot of the trunk, and `y` is up.
"""

from typing import NamedTuple


class Spot(NamedTuple):
    x: int
    y: int
    z: int


class Blade(NamedTuple):
    one: Spot
    two: Spot
    three: Spot


# The crown that the answer is good for: 20 m to each side and 32 m high.
SIDE, TOP = 20_000_000, 32_000_000

# A direction needs no unit, only enough digits.
DIGITS = 1_000_000


def out(p: Spot) -> int:
    """The squared distance from the trunk's line."""
    return p.x * p.x + p.z * p.z


def apart(p: Spot, q: Spot) -> int:
    """The squared distance between two corners."""
    return (p.x - q.x) ** 2 + (p.y - q.y) ** 2 + (p.z - q.z) ** 2


def along(way: Spot, p: Spot) -> int:
    """How far along `way` a corner is."""
    return way.x * p.x + way.y * p.y + way.z * p.z


def inside(p: Spot, high: bool) -> bool:
    """Whether a corner is in the crown, and higher than it is far from the trunk's line, or not, as `high` says."""
    if not 1 <= p.y <= TOP or out(p) > SIDE**2:
        return False
    # The wind's formula has a kink where the two are equal, and another on the trunk's line.
    return 500_000**2 <= out(p) <= p.y**2 if high else p.y**2 <= out(p)


def size(t: Blade) -> int:
    """How much the wind can bend a triangle out of place: three times its longest side and its shortest, squared."""
    sides = apart(t.one, t.two), apart(t.two, t.three), apart(t.three, t.one)
    return 3 * max(sides) + min(sides)


def clear(a: Blade, b: Blade, way: Spot) -> bool:
    """Whether the two triangles never touch. True is a promise, and False only means "not shown"."""
    if max(abs(way.x), abs(way.y), abs(way.z)) > DIGITS:
        return False
    high = out(a.one) < a.one.y ** 2
    if not all(inside(p, high) for p in (*a, *b)):
        return False
    # Up to sides of 77 mm.
    if size(a) > 24_000_000_000 or size(b) > 24_000_000_000:
        return False
    # The gap that is enough for triangles of this size, rounded up.
    width = (820 * (size(a) + size(b)) + 2_315_399_999_999) // 100_000_000_000
    gap = min(along(way, p) for p in a) - max(along(way, p) for p in b)
    return gap > 0 and along(way, way) * width**2 < gap**2
