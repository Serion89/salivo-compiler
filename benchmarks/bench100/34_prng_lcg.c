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

int main() {
    int64_t n = 50000000;
    uint64_t state = 0x853c49e6748fea9bULL;
    double t0 = get_ms();
    uint64_t xor_sum = 0;
    for (int64_t i = 0; i < n; i++) {
        state = state * 6364136223846793005ULL + 1442695040888963407ULL;
        xor_sum ^= state;
    }
    printf("[RESULT] Compute: %.2f ms, Xor: %llu\n", get_ms()-t0, xor_sum);
    return 0;
}
