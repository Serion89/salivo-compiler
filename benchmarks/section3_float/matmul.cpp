#include <iostream>
#include <vector>
#include <cstdint>

#if defined(_MSC_VER)
__declspec(noinline)
#else
__attribute__((noinline))
#endif
double run_matmul(int64_t n) {
    std::vector<double> a(n * n, 0.0);
    std::vector<double> b(n * n, 0.0);
    std::vector<double> c(n * n, 0.0);

    for (int64_t i = 0; i < n; i++) {
        for (int64_t j = 0; j < n; j++) {
            int64_t offset = i * n + j;
            a[offset] = ((double)((i + j) % 100)) * 0.01;
            b[offset] = ((double)((i * j) % 100)) * 0.01;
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

    return c[0] + c[(n - 1) * n + (n - 1)];
}

int main() {
    int64_t n = 300;
    double chk = run_matmul(n);
    std::cout << "Matmul Complete: checksum=" << (int64_t)(chk * 1000.0) << "\n";
    return 0;
}
