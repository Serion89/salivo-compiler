#include <stdio.h>
#include <stdint.h>

__declspec(noinline) int64_t ackermann(int64_t m, int64_t n) {
    if (m == 0) return n + 1;
    if (n == 0) return ackermann(m - 1, 1);
    return ackermann(m - 1, ackermann(m, n - 1));
}

int main() {
    int64_t res = ackermann(3, 11);
    printf("Ackermann Complete: ack(3,11)=%lld\n", (long long)res);
    return 0;
}
