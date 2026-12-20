from dataclasses import dataclass
from typing import Optional


@dataclass
class Point:
    x: int
    y: int


def midpoint(a: Point, b: Point) -> Point:
    return Point((a.x + b.x) // 2, (a.y + b.y) // 2)


def parse_pair(text: str) -> tuple[int, int]:
    a, b = text.split(",")
    return int(a), int(b)


def first_upper(text: str):  # a char, or None: bridge with --sig "fn first_upper(text: &str) -> Option<char>"
    for c in text:
        if c.isupper():
            return c
    return None


def push_sorted(xs: list[int], x: int) -> None:
    xs.append(x)
    xs.sort()
