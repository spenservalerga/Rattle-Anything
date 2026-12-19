/* Small numeric helpers, as C often has them. */
#include <stdint.h>
#include <stddef.h>
#include <stdbool.h>

/* The sum of xs, in 64 bits. */
int64_t sum(const int32_t *xs, size_t n) {
    int64_t s = 0;
    for (size_t i = 0; i < n; i++) s += xs[i];
    return s;
}

/* The mean, rounded toward zero, or 0 for no values. C's / truncates. */
int mean(const int *xs, size_t n) {
    if (n == 0) return 0;
    long long s = 0;
    for (size_t i = 0; i < n; i++) s += xs[i];
    return (int)(s / (long long)n);
}

/* Sorts xs in place, ascending (insertion sort). */
void sort_bytes(uint8_t *xs, size_t n) {
    for (size_t i = 1; i < n; i++) {
        uint8_t v = xs[i];
        size_t j = i;
        while (j > 0 && xs[j - 1] > v) { xs[j] = xs[j - 1]; j--; }
        xs[j] = v;
    }
}

/* Whether s reads the same backwards, byte by byte. */
bool is_palindrome(const char *s) {
    size_t n = 0;
    while (s[n]) n++;
    for (size_t i = 0; i < n / 2; i++)
        if (s[i] != s[n - 1 - i]) return false;
    return true;
}
