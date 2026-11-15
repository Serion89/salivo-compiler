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
    int count = 6250000;
    int64_t* b = (int64_t*)malloc(count * 8);
    for (int i = 0; i < count; i++) b[i] = i & 255;
    double t0 = get_ms();
    int64_t sum = 0;
    for (int j = 0; j < count; j++) sum += b[j];
    printf("[RESULT] Compute: %.2f ms, Sum: %lld\n", get_ms()-t0, sum);
    free(b);
    return 0;
}
