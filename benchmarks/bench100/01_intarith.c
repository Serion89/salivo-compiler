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
    int64_t n = 10000000, sum = 0;
    double t0 = get_ms();
    for (int64_t i = 0; i < n; i++) sum += (i*i + i*7 - i/3);
    printf("[RESULT] Compute: %.2f ms, Checksum: %lld\n", get_ms()-t0, sum);
    return 0;
}
