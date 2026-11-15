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

static int fib(int n) { if(n <= 1) return n; return fib(n-1) + fib(n-2); }
int main() {
    double t0 = get_ms();
    int r = fib(40);
    printf("[RESULT] Compute: %.2f ms, Fib: %d\n", get_ms()-t0, r);
    return 0;
}
