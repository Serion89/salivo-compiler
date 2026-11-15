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

NOINLINE double run_matmul(int64_t n) {
    double *a = (double *)malloc(n * n * sizeof(double));
    double *b = (double *)malloc(n * n * sizeof(double));
    double *c = (double *)malloc(n * n * sizeof(double));
    if (!a || !b || !c) return 0.0;

    for (int64_t i = 0; i < n; i++) {
        for (int64_t j = 0; j < n; j++) {
            int64_t offset = i * n + j;
            a[offset] = ((double)((i + j) % 100)) * 0.01;
            b[offset] = ((double)((i * j) % 100)) * 0.01;
            c[offset] = 0.0;
        }
    }

    double t0 = get_time_ms();

    for (int64_t i = 0; i < n; i++) {
        for (int64_t j = 0; j < n; j++) {
            double sum = 0.0;
            for (int64_t k = 0; k < n; k++) {
                sum += a[i * n + k] * b[k * n + j];
            }
            c[i * n + j] = sum;
        }
    }

    double t1 = get_time_ms();
    double ms = t1 - t0;

    double checksum = c[0] + c[(n - 1) * n + (n - 1)];
    printf("RESULT: chk=%.6f compute_ms=%.2f\n", checksum, ms);

    free(a);
    free(b);
    free(c);
    return checksum;
}

int main() {
    run_matmul(400);
    return 0;
}
