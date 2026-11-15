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
    int n = 1000000;
    int64_t* a = (int64_t*)malloc(n * 8);
    for (int i = 0; i < n; i++) a[i] = (int64_t)i * 3;
    int queries = 5000000;
    double t0 = get_ms();
    int found = 0;
    for (int q = 0; q < queries; q++) {
        int64_t target = ((int64_t)q * 7) % (n * 3);
        int low = 0, high = n - 1;
        while (low <= high) {
            int mid = (low + high) / 2;
            int64_t val = a[mid];
            if (val == target) { found++; break; }
            if (val < target) low = mid + 1; else high = mid - 1;
        }
    }
    printf("[RESULT] Compute: %.2f ms, Found: %d\n", get_ms()-t0, found);
    free(a);
    return 0;
}
