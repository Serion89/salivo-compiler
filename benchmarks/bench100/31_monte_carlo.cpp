#include <iostream>
#include <vector>
#include <chrono>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <windows.h>

static double get_ms() {
    static LARGE_INTEGER f; static int init=0;
    if(!init){ QueryPerformanceFrequency(&f); init=1; }
    LARGE_INTEGER c; QueryPerformanceCounter(&c);
    return (double)c.QuadPart / (double)f.QuadPart * 1000.0;
}

int main() {
    int64_t n = 10000000;
    uint64_t seed = 123456789ULL;
    double t0 = get_ms();
    int64_t in_circle = 0;
    for (int64_t i = 0; i < n; i++) {
        seed = seed * 6364136223846793005ULL + 1442695040888963407ULL;
        double x = (double)(seed & 0xFFFF) / 65535.0;
        seed = seed * 6364136223846793005ULL + 1442695040888963407ULL;
        double y = (double)(seed & 0xFFFF) / 65535.0;
        if (x*x + y*y <= 1.0) in_circle++;
    }
    double pi = 4.0 * (double)in_circle / (double)n;
    printf("[RESULT] Compute: %.2f ms, Pi: %.6f, InCircle: %lld\n", get_ms()-t0, pi, in_circle);
    return 0;
}
