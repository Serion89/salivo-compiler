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
    int n = 10000000;
    double* a = (double*)malloc(n * sizeof(double));
    double* b = (double*)malloc(n * sizeof(double));
    for (int i = 0; i < n; i++) {
        a[i] = (double)(i & 127) * 0.125;
        b[i] = (double)((i + 3) & 127) * 0.0625;
    }
    double t0 = get_ms();
    double dot = 0.0;
    for (int i = 0; i < n; i++) {
        dot += a[i] * b[i];
    }
    printf("[RESULT] Compute: %.2f ms, Dot: %.2f\n", get_ms()-t0, dot);
    free(a); free(b);
    return 0;
}
