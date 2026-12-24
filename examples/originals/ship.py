"""A ship that nobody can crash, whoever steers it.

A cave is one byte for each cell, row after row, with `width` cells in a row: 0 is open, anything else is rock. The
ship is 5 cells wide and 5 high, and its place is the cell in its middle, as two numbers of 32 bits. So a cave ends at
row 4,294,967,295, if not before. Each tick it moves as far as in the last
one, and the pilot can push that by 1 cell at most, to each side. So a fast ship needs many ticks to stop.

A push is a number: `push % 3` is 0 to push left, 1 for nothing and 2 to push right. `push // 3 % 3` is the same for up
and down.
"""

from typing import Optional

Place = tuple[int, int]

# The most rows that a cave has.
ROWS = 2**32

# How far the ship reaches from its middle.
REACH = 2


def is_open(cave: bytes, width: int, a: Place, b: Place) -> bool:
    """Whether the ship can go from `a` to `b`: the smallest box around it in both places has no rock in it."""
    left, right = min(a[0], b[0]) - REACH, max(a[0], b[0]) + REACH
    top, bottom = min(a[1], b[1]) - REACH, max(a[1], b[1]) + REACH
    if left < 0 or top < 0 or right >= width or bottom >= min(len(cave) // width, ROWS):
        return False
    return not any(any(cave[y * width + left : y * width + right + 1]) for y in range(top, bottom + 1))


def slower(was: int, now: int) -> int:
    """Where full brakes take the ship from `now`: as far as it came from `was`, less 1."""
    if now > was:
        return now + (now - was - 1)
    if now < was:
        return now - (was - now - 1)
    return now


def can_stop(cave: bytes, width: int, was: Place, now: Place) -> bool:
    """Whether the ship can come to rest without touching rock, if it brakes from now on."""
    while was != now:
        after = slower(was[0], now[0]), slower(was[1], now[1])
        if not is_open(cave, width, now, after):
            return False
        was, now = now, after
    return is_open(cave, width, now, now)


def steer(cave: bytes, width: int, was_x: int, was_y: int, x: int, y: int, push: int) -> Place:
    """Where the ship goes next. The pilot's push counts only if the ship could still stop after it. Else it brakes."""
    was, now = (was_x, was_y), (x, y)
    after = 2 * x - was_x + push % 3 - 1, 2 * y - was_y + push // 3 % 3 - 1
    if is_open(cave, width, now, after) and can_stop(cave, width, now, after):
        return after
    after = slower(was_x, x), slower(was_y, y)
    # A ship that could stop before can brake now. For one that couldn't, this is where it hits the rock.
    return after if is_open(cave, width, now, after) else now


def fly(cave: bytes, width: int, x: int, y: int, pushes: bytes) -> Optional[list[Place]]:
    """Where a ship is after each push, if it starts at rest. None if there is rock where it starts."""
    if not is_open(cave, width, (x, y), (x, y)):
        return None
    was, now, path = (x, y), (x, y), []
    for push in pushes:
        was, now = now, steer(cave, width, *was, *now, push)
        path.append(now)
    return path
