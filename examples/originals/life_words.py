"""Conway's Game of Life with 64 cells in each number, by way of the plain version in life.py.

Cell `k` of a word is the bit worth 2**k, and `across` is the number of words in a row.
"""

from life import step


def step_words(words: list[int], across: int) -> list[int]:
    """The board one generation later."""
    cells = [word >> k & 1 == 1 for word in words for k in range(64)]
    after = step(cells, 64 * across)
    return [sum(after[i + k] << k for k in range(64)) for i in range(0, len(after), 64)]
