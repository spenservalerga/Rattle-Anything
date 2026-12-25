#include <stddef.h>
#include <stdint.h>
#include <string.h>

/* `ECHO 5 hello` asks for its 5 bytes back. This adds them up. */
uint32_t echo(const uint8_t *msg, size_t len) {
    if (len < 5 || memcmp(msg, "ECHO ", 5) != 0)
        return 0;
    size_t at = 5, count = 0;
    while (at < len && msg[at] >= '0' && msg[at] <= '9' && count < 1000)
        count = count * 10 + (msg[at++] - '0');
    if (at == len || msg[at++] != ' ')
        return 0;
    uint32_t sum = 0;
    for (size_t i = 0; i < count; i++)
        sum += msg[at + i];
    return sum;
}
