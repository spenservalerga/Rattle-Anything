/* A C original with structs: by value, nested, and through const and non-const pointers.
   `rattle-anything bridge rect.c --all`. */
#include <stdint.h>
#include <stdbool.h>

struct point { int32_t x, y; };

typedef struct {
    struct point lo;
    struct point hi;
    bool open;
} box_t;

/* The middle of a and b. */
struct point mid(struct point a, struct point b) {
    struct point m = { (a.x + b.x) / 2, (a.y + b.y) / 2 };
    return m;
}

/* Grows box b by k on every side; false if it is open. */
bool grow(box_t *b, int32_t k) {
    if (b->open) return false;
    b->lo.x -= k; b->lo.y -= k;
    b->hi.x += k; b->hi.y += k;
    return true;
}

int64_t area(const box_t *b) {
    return (int64_t)(b->hi.x - b->lo.x) * (b->hi.y - b->lo.y);
}

int main(void) { return 0; }
