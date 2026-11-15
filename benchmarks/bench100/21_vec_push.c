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
    int n = 2000000;
    int cap = 16, len = 0;
    int64_t* v = (int64_t*)malloc(cap * 8);
    double t0 = get_ms();
    for (int i = 0; i < n; i++) {
        if (len == cap) { cap *= 2; v = (int64_t*)realloc(v, cap * 8); }
        v[len++] = (int64_t)i * 5;
    }
    int64_t sum = 0;
    for (int j = 0; j < 1000; j++) sum += v[j * 2000];
    printf("[RESULT] Compute: %.2f ms, Len: %d, Sum: %lld\n", get_ms()-t0, len, sum);
    free(v);
    return 0;
}
