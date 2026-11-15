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
    int n = 500000; int64_t total = 0;
    double t0 = get_ms();
    for (int i = 0; i < n; i++) {
        int64_t h = 5381 + i;
        for (int j = 0; j < 50; j++) h = ((h << 5) + h) + 65;
        total ^= h;
    }
    printf("[RESULT] Compute: %.2f ms, Hash: %lld\n", get_ms()-t0, total);
    return 0;
}
