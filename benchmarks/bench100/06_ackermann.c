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

static int ack(int m, int n) {
    if(m == 0) return n + 1;
    if(n == 0) return ack(m - 1, 1);
    return ack(m - 1, ack(m, n - 1));
}
int main() {
    double t0 = get_ms();
    int r = ack(3, 11);
    printf("[RESULT] Compute: %.2f ms, Ack: %d\n", get_ms()-t0, r);
    return 0;
}
