#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>

__declspec(noinline) int64_t count_primes_sieve(int64_t n) {
    int64_t *flags = (int64_t *)malloc(n * sizeof(int64_t));
    if (!flags) return 0;
    for (int64_t i = 0; i < n; i++) flags[i] = 1;
    flags[0] = 0;
    flags[1] = 0;

    for (int64_t p = 2; p * p < n; p++) {
        if (flags[p] == 1) {
            for (int64_t mult = p * p; mult < n; mult += p) {
                flags[mult] = 0;
            }
        }
    }

    int64_t count = 0;
    for (int64_t j = 2; j < n; j++) {
        if (flags[j] == 1) count++;
    }

    free(flags);
    return count;
}

int main() {
    int64_t limit = 10000000;
    int64_t total = count_primes_sieve(limit);
    printf("Prime Sieve Complete: count=%lld\n", (long long)total);
    return 0;
}
