def last_index(xs, key):
    return next((i for i in reversed(range(len(xs))) if xs[i] == key), None)
