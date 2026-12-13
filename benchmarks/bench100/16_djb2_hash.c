#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <string.h>
#include <windows.h>
static int64_t get_ns() {
    static LARGE_INTEGER f; static int init=0;
    if(!init){ QueryPerformanceFrequency(&f); init=1; }
    LARGE_INTEGER c; QueryPerformanceCounter(&c);
    return (int64_t)((double)c.QuadPart * 1e9 / (double)f.QuadPart);
}

int main() {
    int n = 500000;
    // Target >= 50 ms (~0.02 ms/rep)
    int reps = 3000;
    int64_t t0 = get_ns();
    int64_t base = 0, prev = 0;
    int bad = 0;
    for (int rep = 0; rep < reps; rep++) {
        // Anti-fold: carry runtime (prev - base == 0) into seed outside hot loop
        int64_t h0 = 5381 + (prev - base);
        int64_t cur = 0;
        for (int i = 0; i < n; i++) {
            int64_t h = h0 + i;
            for (int j = 0; j < 50; j++) h = ((h << 5) + h) + 65;
            cur ^= h;
        }
        if (rep == 0) base = cur; else if (cur != base) bad = 1;
        prev = cur;
    }
    int64_t total = bad ? -1 : base;
    int64_t ns = get_ns() - t0;
    printf("[RESULT] Compute: %.2f ms, Hash: %lld, ns: %lld, reps: %d\n", ((double)ns / (double)reps) / 1e6, (long long)total, (long long)ns, reps);
    return 0;
}
