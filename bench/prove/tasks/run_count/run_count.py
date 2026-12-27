from itertools import groupby


def run_count(xs):
    return sum(1 for _ in groupby(xs))
