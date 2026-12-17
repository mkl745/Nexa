/* A plain C program calling into a Nexa static library. */
#include "nexa_lib.h"

#include <stdio.h>

int main(void) {
    int32_t sum = nx_u_nexa_add(40, 2);
    Vec2 v = nx_u_nexa_scale((Vec2){1.5, -2.0}, 4.0);
    Bytes4 bytes = {1, 2, 3, 4};
    uint32_t sum_bytes = nx_u_nexa_checksum(bytes);

    printf("add=%d\n", sum);
    printf("scale=%g,%g\n", v.x, v.y);
    printf("checksum=%u\n", sum_bytes);
    return (sum == 42 && v.x == 6.0 && v.y == -8.0 && sum_bytes != 0) ? 0 : 1;
}
