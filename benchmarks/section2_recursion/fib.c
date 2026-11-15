#include <stdio.h>
#include <stdint.h>

__declspec(noinline) int64_t fib(int64_t n) {
    if (n <= 1) return n;
    return fib(n - 1) + fib(n - 2);
}

int main() {
    int64_t n = 40;
    int64_t res = fib(n);
    printf("Fibonacci Complete: fib(40)=%lld\n", (long long)res);
    return 0;
}
