#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>

#ifdef _WIN32
#include <windows.h>
#define NOINLINE __declspec(noinline)
static inline double get_time_ms() {
    LARGE_INTEGER freq, t;
    QueryPerformanceFrequency(&freq);
    QueryPerformanceCounter(&t);
    return (double)t.QuadPart * 1000.0 / (double)freq.QuadPart;
}
#else
#include <time.h>
#define NOINLINE __attribute__((noinline))
static inline double get_time_ms() {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (double)ts.tv_sec * 1000.0 + (double)ts.tv_nsec / 1e6;
}
#endif

NOINLINE int64_t count_primes(int64_t limit) {
    uint8_t *flags = (uint8_t *)malloc(limit);
    if (!flags) return 0;
    for (int64_t i = 0; i < limit; i++) {
        flags[i] = 1;
    }
    flags[0] = 0;
    flags[1] = 0;

    for (int64_t p = 2; p * p < limit; p++) {
        if (flags[p] == 1) {
            for (int64_t mult = p * p; mult < limit; mult += p) {
                flags[mult] = 0;
            }
        }
    }

    int64_t count = 0;
    for (int64_t j = 2; j < limit; j++) {
        if (flags[j] == 1) {
            count++;
        }
    }

    free(flags);
    return count;
}

int main() {
    int64_t limit = 20000000;
    double t0 = get_time_ms();

    int64_t total = count_primes(limit);

    double t1 = get_time_ms();
    double ms = t1 - t0;
    printf("RESULT: count=%lld compute_ms=%.2f\n", (long long)total, ms);
    return 0;
}
