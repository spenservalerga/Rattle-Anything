"""A ship in a cave with three directions, which nobody can crash, whoever steers it. `ship.py` is the flat one.

A cave is one byte for each cell: 0 is open, anything else is rock. It is kept row after row and layer after layer,
with `width` cells in a row and `height` rows in a layer. The ship is a cube of 5 cells on each side, and its place is
the cell in its middle, as three numbers of 32 bits. So a cave ends at layer 4,294,967,295, if not before. Each tick it
moves as far as in the last one, and the pilot can push that by 1 cell at most, in each direction.

A push is a number: `push % 3` is 0 to push left, 1 for nothing and 2 to push right. `push // 3 % 3` is the same for up
and down, and `push // 9 % 3` for back and ahead.
"""

from typing import Optional

Place = tuple[int, int, int]

# The most layers that a cave has.
LAYERS = 2**32

# How far the ship reaches from its middle.
REACH = 2


def is_open(cave: bytes, width: int, height: int, a: Place, b: Place) -> bool:
    """Whether the ship can go from `a` to `b`: the smallest box around it in both places has no rock in it."""
    left, top, front = (min(a[k], b[k]) - REACH for k in range(3))
    right, bottom, back = (max(a[k], b[k]) + REACH for k in range(3))
    if left < 0 or top < 0 or front < 0 or right >= width or bottom >= height:
        return False
    if back >= min(len(cave) // width // height, LAYERS):
        return False
    for z in range(front, back + 1):
        for y in range(top, bottom + 1):
            row = (z * height + y) * width
            if any(cave[row + left : row + right + 1]):
                return False
    return True


def slower(was: int, now: int) -> int:
    """Where full brakes take the ship from `now`: as far as it came from `was`, less 1."""
    if now > was:
        return now + (now - was - 1)
    if now < was:
        return now - (was - now - 1)
    return now


def brake(was: Place, now: Place) -> Place:
    """The same in all three directions."""
    return slower(was[0], now[0]), slower(was[1], now[1]), slower(was[2], now[2])


def can_stop(cave: bytes, width: int, height: int, was: Place, now: Place) -> bool:
    """Whether the ship can come to rest without touching rock, if it brakes from now on."""
    while was != now:
        after = brake(was, now)
        if not is_open(cave, width, height, now, after):
            return False
        was, now = now, after
    return is_open(cave, width, height, now, now)


def steer(cave: bytes, width: int, height: int, was: Place, now: Place, push: int) -> Place:
    """Where the ship goes next. The pilot's push counts only if the ship could still stop after it. Else it brakes."""
    after = (
        2 * now[0] - was[0] + push % 3 - 1,
        2 * now[1] - was[1] + push // 3 % 3 - 1,
        2 * now[2] - was[2] + push // 9 % 3 - 1,
    )
    if is_open(cave, width, height, now, after) and can_stop(cave, width, height, now, after):
        return after
    after = brake(was, now)
    # A ship that could stop before can brake now. For one that couldn't, this is where it hits the rock.
    return after if is_open(cave, width, height, now, after) else now


def fly(cave: bytes, width: int, height: int, start: Place, pushes: bytes) -> Optional[list[Place]]:
    """Where a ship is after each push, if it starts at rest. None if there is rock where it starts."""
    if not is_open(cave, width, height, start, start):
        return None
    was, now, path = start, start, []
    for push in pushes:
        was, now = now, steer(cave, width, height, was, now, push)
        path.append(now)
    return path
