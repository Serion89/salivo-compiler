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

#define ARRAYS 2000
#define LEN 200
static int arr[LEN];
int main() {
    double t0 = get_ms();
    int64_t checksum = 0;
    for (int a = 0; a < ARRAYS; a++) {
        for (int i = 0; i < LEN; i++) arr[i] = (a * 1000 + i * 37 + 13) % 9973;
        // Bubble sort with early termination
        for (int i = 0; i < LEN - 1; i++) {
            int swapped = 0;
            for (int j = 0; j < LEN - i - 1; j++) {
                if (arr[j] > arr[j + 1]) {
                    int tmp = arr[j]; arr[j] = arr[j + 1]; arr[j + 1] = tmp;
                    swapped = 1;
                }
            }
            if (!swapped) break;
        }
        checksum += arr[0] + arr[LEN - 1];
    }
    printf("[RESULT] Compute: %.2f ms, Checksum: %lld\n", get_ms()-t0, checksum);
    return 0;
}
