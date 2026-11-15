#include <stdio.h>

long long fib(long long n) {
    if (n <= 1) return n;
    return fib(n - 1) + fib(n - 2);
}

int main() {
    long long result = fib(36);
    printf("Fib(36) = %lld\n", result);
    return 0;
}
