from itertools import groupby


def runs(xs):
    return [(x, len(list(same))) for x, same in groupby(xs)]
