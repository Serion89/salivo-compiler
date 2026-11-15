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
    int cap = 65536, mask = cap - 1;
    int64_t* ring = (int64_t*)malloc(cap * 8);
    int n = 1000000;
    double t0 = get_ms();
    int head = 0, tail = 0; int64_t sum = 0;
    for (int i = 0; i < n; i++) {
        ring[head & mask] = i; head++;
        if (head - tail >= 16) { sum += ring[tail & mask]; tail++; }
    }
    while (tail < head) { sum += ring[tail & mask]; tail++; }
    printf("[RESULT] Compute: %.2f ms, Checksum: %lld\n", get_ms()-t0, sum);
    free(ring);
    return 0;
}
