#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <windows.h>

static double get_time_ms() {
    static LARGE_INTEGER freq;
    static int initialized = 0;
    if (!initialized) {
        QueryPerformanceFrequency(&freq);
        initialized = 1;
    }
    LARGE_INTEGER counter;
    QueryPerformanceCounter(&counter);
    return (double)counter.QuadPart / (double)freq.QuadPart * 1000.0;
}

void quicksort(int64_t* buf, int64_t low, int64_t high) {
    while (low < high) {
        int64_t mid = low + (high - low) / 2;
        int64_t pivot = buf[mid];
        int64_t i = low;
        int64_t j = high;

        while (i <= j) {
            while (buf[i] < pivot) i++;
            while (buf[j] > pivot) j--;
            if (i <= j) {
                int64_t tmp = buf[i];
                buf[i] = buf[j];
                buf[j] = tmp;
                i++;
                j--;
            }
        }

        if (j - low < high - i) {
            if (low < j) quicksort(buf, low, j);
            low = i;
        } else {
            if (i < high) quicksort(buf, i, high);
            high = j;
        }
    }
}

int main() {
    int64_t count = 200000;
    int64_t* buf = (int64_t*)malloc(count * sizeof(int64_t));
    int64_t rng = 123456789;
    for (int64_t k = 0; k < count; k++) {
        rng = (rng * 1103515245 + 12345) & 0x7FFFFFFF;
        buf[k] = rng;
    }

    double t0 = get_time_ms();
    quicksort(buf, 0, count - 1);
    double t1 = get_time_ms();

    int sorted = 1;
    for (int64_t k = 0; k < count - 1; k++) {
        if (buf[k] > buf[k + 1]) {
            sorted = 0;
        }
    }

    printf("[QUICKSORT] Elements: %lld, Sorted: %s, Compute: %.2f ms\n", count, sorted ? "true" : "false", t1 - t0);
    free(buf);
    return 0;
}
