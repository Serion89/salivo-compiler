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

static void sift(int64_t* a, int root, int end) {
    while (root*2 + 1 <= end) {
        int child = root*2 + 1;
        if (child+1 <= end && a[child] < a[child+1]) child++;
        if (a[root] < a[child]) {
            int64_t t = a[root]; a[root] = a[child]; a[child] = t;
            root = child;
        } else break;
    }
}
int main() {
    int n = 100000;
    int64_t* a = (int64_t*)malloc(n * 8);
    int64_t seed = 987654321;
    for (int i = 0; i < n; i++) { seed = (seed*1103515245 + 12345) & 2147483647; a[i] = seed; }
    double t0 = get_ms();
    for (int s = (n-2)/2; s >= 0; s--) sift(a, s, n-1);
    for (int e = n-1; e > 0; e--) {
        int64_t t = a[e]; a[e] = a[0]; a[0] = t;
        sift(a, 0, e-1);
    }
    printf("[RESULT] Compute: %.2f ms, Checksum: %lld\n", get_ms()-t0, a[0]);
    free(a);
    return 0;
}
