#include <stdio.h>
#include <stdbool.h>

bool is_prime(long long n) {
    if (n <= 1) return false;
    long long d = 2;
    while (d * d <= n) {
        if (n % d == 0) return false;
        d++;
    }
    return true;
}

long long count_primes(long long limit) {
    long long count = 0;
    for (long long i = 2; i <= limit; i++) {
        if (is_prime(i)) count++;
    }
    return count;
}

int main() {
    long long total = count_primes(100000);
    printf("Primes up to 100,000 = %lld\n", total);
    return 0;
}
