#include <iostream>
#include <cstdint>

#if defined(_MSC_VER)
__declspec(noinline)
#else
__attribute__((noinline))
#endif
int64_t fib(int64_t n) {
    if (n <= 1) return n;
    return fib(n - 1) + fib(n - 2);
}

int main() {
    int64_t n = 40;
    int64_t res = fib(n);
    std::cout << "Fibonacci Complete: fib(40)=" << res << "\n";
    return 0;
}
