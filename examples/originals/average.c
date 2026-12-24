/* The average of a class's scores. Two things are wrong with it, and it looks fine. */
int average(const int *scores, int count) {
    int total = 0;
    for (int i = 0; i < count; i++)
        total += scores[i];
    return total / count;
}
