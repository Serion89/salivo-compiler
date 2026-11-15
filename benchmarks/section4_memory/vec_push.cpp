#include <iostream>
#include <vector>
#include <cstdint>

#if defined(_MSC_VER)
__declspec(noinline)
#else
__attribute__((noinline))
#endif
int64_t run_vec_push(size_t count) {
    std::vector<int64_t> v;
    for (size_t i = 0; i < count; i++) {
        v.push_back((int64_t)(i * 3 + 1));
    }

    int64_t checksum = 0;
    for (size_t j = 0; j < count; j++) {
        checksum += v[j] % 100;
    }
    return checksum;
}

int main() {
    size_t n = 2000000;
    int64_t chk = run_vec_push(n);
    std::cout << "Vec Push Complete: checksum=" << chk << "\n";
    return 0;
}
