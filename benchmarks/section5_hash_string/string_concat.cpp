#include <iostream>
#include <string>
#include <cstdint>

#if defined(_MSC_VER)
__declspec(noinline)
#else
__attribute__((noinline))
#endif
int64_t run_string_bench(size_t count) {
    int64_t total_len = 0;
    for (size_t i = 0; i < count; i++) {
        std::string num_str = std::to_string(i);
        std::string formatted = "record_id_" + num_str;
        total_len += formatted.length();
    }
    return total_len;
}

int main() {
    size_t count = 50000;
    int64_t res = run_string_bench(count);
    std::cout << "String Benchmark Complete: total_len=" << res << "\n";
    return 0;
}
