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

static void merge_sort(int64_t* a, int64_t* b, int n) {
    for (int width = 1; width < n; width <<= 1) {
        for (int i = 0; i < n; i += 2 * width) {
            int left = i, mid = i + width, right = i + 2 * width;
            if (mid > n) mid = n;
            if (right > n) right = n;
            int l = left, r = mid, k = left;
            while (l < mid && r < right) {
                if (a[l] <= a[r]) b[k++] = a[l++];
                else b[k++] = a[r++];
            }
            while (l < mid) b[k++] = a[l++];
            while (r < right) b[k++] = a[r++];
        }
        for (int i = 0; i < n; i++) a[i] = b[i];
    }
}
int main() {
    int n = 100000;
    int64_t* a = (int64_t*)malloc(n * sizeof(int64_t));
    int64_t* b = (int64_t*)malloc(n * sizeof(int64_t));
    for (int i = 0; i < n; i++) a[i] = (i * 2654435761LL) & 0xFFFFFF;
    double t0 = get_ms();
    merge_sort(a, b, n);
    int64_t checksum = a[0] + a[n/2] + a[n-1];
    printf("[RESULT] Compute: %.2f ms, Checksum: %lld\n", get_ms()-t0, checksum);
    free(a); free(b);
    return 0;
}
