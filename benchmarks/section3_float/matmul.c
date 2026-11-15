#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>

__declspec(noinline) double run_matmul(int64_t n) {
    double *a = (double *)malloc(n * n * sizeof(double));
    double *b = (double *)malloc(n * n * sizeof(double));
    double *c = (double *)malloc(n * n * sizeof(double));
    if (!a || !b || !c) return 0.0;

    for (int64_t i = 0; i < n; i++) {
        for (int64_t j = 0; j < n; j++) {
            int64_t offset = i * n + j;
            a[offset] = ((double)((i + j) % 100)) * 0.01;
            b[offset] = ((double)((i * j) % 100)) * 0.01;
            c[offset] = 0.0;
        }
    }

    for (int64_t i = 0; i < n; i++) {
        for (int64_t j = 0; j < n; j++) {
            double sum = 0.0;
            for (int64_t k = 0; k < n; k++) {
                sum += a[i * n + k] * b[k * n + j];
            }
            c[i * n + j] = sum;
        }
    }

    double checksum = c[0] + c[(n - 1) * n + (n - 1)];

    free(a);
    free(b);
    free(c);
    return checksum;
}

int main() {
    int64_t n = 300;
    double chk = run_matmul(n);
    printf("Matmul Complete: checksum=%lld\n", (long long)(chk * 1000.0));
    return 0;
}
