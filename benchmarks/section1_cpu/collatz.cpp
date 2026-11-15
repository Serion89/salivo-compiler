#include <iostream>
#include <cstdint>

#if defined(_MSC_VER)
__declspec(noinline)
#else
__attribute__((noinline))
#endif
int64_t collatz_len(int64_t n) {
    int64_t steps = 0;
    int64_t val = n;
    while (val > 1) {
        if (val % 2 == 0) {
            val /= 2;
        } else {
            val = 3 * val + 1;
        }
        steps++;
    }
    return steps;
}

#if defined(_MSC_VER)
__declspec(noinline)
#else
__attribute__((noinline))
#endif
int64_t run_collatz(int64_t limit) {
    int64_t max_steps = 0;
    int64_t total_steps = 0;
    for (int64_t i = 1; i <= limit; i++) {
        int64_t s = collatz_len(i);
        if (s > max_steps) {
            max_steps = s;
        }
        total_steps += s;
    }
    return total_steps;
}

int main() {
    int64_t limit = 3000000;
    int64_t res = run_collatz(limit);
    std::cout << "Collatz Complete: total=" << res << "\n";
    return 0;
}
