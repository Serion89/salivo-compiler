#include <iostream>
#include <vector>
#include <cstdint>

#if defined(_MSC_VER)
__declspec(noinline)
#else
__attribute__((noinline))
#endif
int64_t count_primes_sieve(int64_t n) {
    std::vector<int64_t> flags(n, 1);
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

    return count;
}

int main() {
    int64_t limit = 10000000;
    int64_t total = count_primes_sieve(limit);
    std::cout << "Prime Sieve Complete: count=" << total << "\n";
    return 0;
}
