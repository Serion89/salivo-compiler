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
    int n = 1000000;
    double* vx = (double*)malloc(n * sizeof(double));
    double* vy = (double*)malloc(n * sizeof(double));
    double* vz = (double*)malloc(n * sizeof(double));
    for (int i = 0; i < n; i++) {
        vx[i] = (double)(i & 127) + 1.0;
        vy[i] = (double)((i * 3) & 127) + 1.0;
        vz[i] = (double)((i * 7) & 127) + 1.0;
    }
    double t0 = get_ms();
    double sum_len = 0.0;
    for (int i = 0; i < n; i++) {
        double d2 = vx[i]*vx[i] + vy[i]*vy[i] + vz[i]*vz[i];
        double inv_len = 1.0 / sqrt(d2);
        vx[i] *= inv_len; vy[i] *= inv_len; vz[i] *= inv_len;
        sum_len += vx[i] + vy[i] + vz[i];
    }
    printf("[RESULT] Compute: %.2f ms, Sum: %.2f\n", get_ms()-t0, sum_len);
    free(vx); free(vy); free(vz);
    return 0;
}
