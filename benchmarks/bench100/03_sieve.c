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
    int limit = 10000000;
    char* prime = (char*)calloc(limit + 1, 1);
    double t0 = get_ms();
    memset(prime, 1, limit + 1);
    prime[0] = prime[1] = 0;
    for (int p = 2; p * p <= limit; p++) {
        if (prime[p]) {
            for (int m = p * p; m <= limit; m += p) prime[m] = 0;
        }
    }
    int count = 0;
    for (int i = 0; i <= limit; i++) if (prime[i]) count++;
    printf("[RESULT] Compute: %.2f ms, Primes: %d\n", get_ms()-t0, count);
    free(prime);
    return 0;
}
