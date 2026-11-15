#include <stdio.h>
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

NOINLINE int64_t fib(int64_t n) {
    if (n <= 1) return n;
    return fib(n - 1) + fib(n - 2);
}

int main() {
    double t0 = get_time_ms();

    int64_t res = fib(38);

    double t1 = get_time_ms();
    double ms = t1 - t0;
    printf("RESULT: val=%lld compute_ms=%.2f\n", (long long)res, ms);
    return 0;
}
