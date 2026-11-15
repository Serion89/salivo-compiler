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
    int n = 200000;
    int table_cap = 65536;
    int64_t* counts = (int64_t*)calloc(table_cap, sizeof(int64_t));
    double t0 = get_ms();
    for (int i = 0; i < n; i++) {
        uint32_t h = 5381;
        uint32_t val = (i * 2654435761U);
        for (int k = 0; k < 6; k++) {
            h = ((h << 5) + h) + (val & 0xFF);
            val >>= 4;
        }
        counts[h & (table_cap - 1)]++;
    }
    int64_t total = 0, non_zero = 0;
    for (int i = 0; i < table_cap; i++) {
        if (counts[i] > 0) { non_zero++; total += counts[i]; }
    }
    printf("[RESULT] Compute: %.2f ms, NonZero: %lld, Total: %lld\n", get_ms()-t0, non_zero, total);
    free(counts);
    return 0;
}
