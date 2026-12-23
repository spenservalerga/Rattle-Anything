"""Conway's Game of Life, on a board that ends at its edges.

A board is one list of cells, row after row, and the width of a row.
"""


def next_state(alive: bool, neighbours: int) -> bool:
    """Three neighbours bring a cell to life, and two or three keep it alive."""
    return neighbours == 3 or (alive and neighbours == 2)


def neighbours(cells: list[bool], width: int, i: int) -> int:
    """How many of the eight cells around cell `i` are alive. Off the board there are none."""
    if width == 0 or i >= len(cells):
        return 0
    x, y = i % width, i // width
    count = 0
    for dy in (-1, 0, 1):
        for dx in (-1, 0, 1):
            nx, ny = x + dx, y + dy
            if (dx, dy) == (0, 0) or not 0 <= nx < width or ny < 0:
                continue
            j = ny * width + nx
            if j < len(cells) and cells[j]:
                count += 1
    return count


def step(cells: list[bool], width: int) -> list[bool]:
    """The board one generation later."""
    return [next_state(cells[i], neighbours(cells, width, i)) for i in range(len(cells))]
