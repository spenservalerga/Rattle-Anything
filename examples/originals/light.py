from enum import Enum


class Light(Enum):
    RED = 1
    YELLOW = 2
    GREEN = 3


def next_light(l: Light, emergency: bool) -> Light:
    if emergency:
        return Light.RED
    if l == Light.RED:
        return Light.GREEN
    if l == Light.GREEN:
        return Light.YELLOW
    return Light.RED
