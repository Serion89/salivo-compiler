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

static int64_t work(int id) {
    int64_t res = id;
    for (int64_t k = 0; k < 50000; k++) res = (res*33 + k) & 2147483647;
    return res;
}
int main() {
    int workers = 500;
    double t0 = get_ms();
    int64_t total = 0;
    for (int i = 0; i < workers; i++) total ^= work(i);
    printf("[RESULT] Compute: %.2f ms, Hash: %lld\n", get_ms()-t0, total);
    return 0;
}
