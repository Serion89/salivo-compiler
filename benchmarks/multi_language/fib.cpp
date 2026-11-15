#include <iostream>

long long fib(long long n) {
    if (n <= 1) return n;
    return fib(n - 1) + fib(n - 2);
}

int main() {
    long long result = fib(36);
    std::cout << "Fib(36) = " << result << "\n"
    return 0;
}
