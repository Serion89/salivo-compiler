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

#define CAP 256
static int keys[CAP];
static int vals[CAP];
static int size = 0;
int main() {
    int ops = 100000;
    double t0 = get_ms();
    int64_t hits = 0, misses = 0;
    for (int i = 0; i < ops; i++) {
        int key = (i * 37 + (i / 10) * 13) % 500;
        int found = -1;
        for (int k = 0; k < size; k++) {
            if (keys[k] == key) { found = k; break; }
        }
        if (found != -1) {
            hits++;
            int k_val = keys[found], v_val = vals[found];
            for (int k = found; k > 0; k--) {
                keys[k] = keys[k-1]; vals[k] = vals[k-1];
            }
            keys[0] = k_val; vals[0] = v_val;
        } else {
            misses++;
            if (size < CAP) size++;
            for (int k = size - 1; k > 0; k--) {
                keys[k] = keys[k-1]; vals[k] = vals[k-1];
            }
            keys[0] = key; vals[0] = i;
        }
    }
    printf("[RESULT] Compute: %.2f ms, Hits: %lld, Misses: %lld\n", get_ms()-t0, hits, misses);
    return 0;
}
