#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <string.h>
#include <windows.h>
static double get_ms() {
    static LARGE_INTEGER f; static int init=0;
    if(!init){ QueryPerformanceFrequency(&f); init=1; }
    LARGE_INTEGER c; QueryPerformanceCounter(&c);
    return (double)c.QuadPart / (double)f.QuadPart * 1000.0;
}

int main() {
    int64_t n = 20000000;
    int64_t x = 123456789;
    double t0 = get_ms();
    for (int64_t i = 0; i < n; i++) {
        x ^= x << 13; x ^= x >> 17; x ^= x << 5; x += i;
    }
    printf("[RESULT] Compute: %.2f ms, State: %lld\n", get_ms()-t0, x);
    return 0;
}
