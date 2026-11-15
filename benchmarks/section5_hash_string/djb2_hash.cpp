#include <iostream>
#include <cstdint>

#if defined(_MSC_VER)
__declspec(noinline)
#else
__attribute__((noinline))
#endif
int64_t run_djb2(int64_t count) {
    int64_t hash = 5381;
    for (int64_t i = 0; i < count; i++) {
        int64_t ch = (i * 17 + 5) % 128;
        hash = hash * 33 + ch;
        if (hash < 0) {
            hash = -hash;
        }
        hash %= 2147483647;
    }
    return hash;
}

int main() {
    int64_t count = 20000000;
    int64_t h = run_djb2(count);
    std::cout << "DJB2 Complete: hash=" << h << "\n";
    return 0;
}
