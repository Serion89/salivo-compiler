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

#define DIM 512
int main() {
    int64_t* m = (int64_t*)malloc(DIM * DIM * sizeof(int64_t));
    for (int i = 0; i < DIM; i++) {
        for (int j = 0; j < DIM; j++) m[i * DIM + j] = i * DIM + j;
    }
    double t0 = get_ms();
    int passes = 10;
    for (int p = 0; p < passes; p++) {
        for (int i = 0; i < DIM; i++) {
            for (int j = i + 1; j < DIM; j++) {
                int64_t tmp = m[i * DIM + j];
                m[i * DIM + j] = m[j * DIM + i];
                m[j * DIM + i] = tmp;
            }
        }
    }
    int64_t trace = 0;
    for (int i = 0; i < DIM; i++) trace += m[i * DIM + i];
    printf("[RESULT] Compute: %.2f ms, Trace: %lld\n", get_ms()-t0, trace);
    free(m);
    return 0;
}
