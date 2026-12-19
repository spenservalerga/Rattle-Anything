def clamp(x: int, lo: int, hi: int) -> int:
    """Limit x to the range [lo, hi]."""
    if lo > hi:
        raise ValueError("lo must not exceed hi")
    return max(lo, min(x, hi))


def count_vowels(text: str) -> int:
    """Count the vowels in text, including accented ones."""
    return sum(1 for c in text.lower() if c in "aeiouáéíóú")


def mean_floor(xs: list[int]) -> int:
    """The mean of xs, rounded down."""
    if not xs:
        raise ValueError("empty")
    return sum(xs) // len(xs)
