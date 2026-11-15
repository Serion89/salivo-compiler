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
    int64_t n = 10000000;
    double sum = 0.0, c = 0.0;
    double t0 = get_ms();
    for (int64_t i = 1; i <= n; i++) {
        double x = 1.0 / (double)(i & 1023);
        if ((i & 1023) == 0) x = 0.001;
        double y = x - c;
        double t = sum + y;
        c = (t - sum) - y;
        sum = t;
    }
    printf("[RESULT] Compute: %.2f ms, Sum: %.6f\n", get_ms()-t0, sum);
    return 0;
}
