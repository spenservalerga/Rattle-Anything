from itertools import accumulate


def rolling_byte(xs):
    return [n % 256 for n in accumulate(xs)]
