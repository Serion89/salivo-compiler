#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <string.h>
#include <math.h>
#include <windows.h>
static double get_ms() {
    static LARGE_INTEGER f; static int init=0;
    if(!init){ QueryPerformanceFrequency(&f); init=1; }
    LARGE_INTEGER c; QueryPerformanceCounter(&c);
    return (double)c.QuadPart / (double)f.QuadPart * 1000.0;
}

#define STACK_CAP 10000
static int64_t stack[STACK_CAP];
int main() {
    int ops = 5000000;
    int sp = 0;
    double t0 = get_ms();
    int64_t checksum = 0;
    for (int i = 0; i < ops; i++) {
        if ((i & 3) != 0 && sp < STACK_CAP) {
            stack[sp++] = i;
        } else if (sp > 0) {
            checksum ^= stack[--sp];
        }
    }
    while (sp > 0) checksum ^= stack[--sp];
    printf("[RESULT] Compute: %.2f ms, Checksum: %lld\n", get_ms()-t0, checksum);
    return 0;
}
