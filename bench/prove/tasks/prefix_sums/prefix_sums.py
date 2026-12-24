def prefix_sums(xs):
    out, sum = [], 0
    for x in xs:
        sum += x
        out.append(sum)
    return out
