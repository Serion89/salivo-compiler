#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>

__declspec(noinline) int64_t run_string_bench(int64_t count) {
    int64_t total_len = 0;
    char buffer[64];
    for (int64_t i = 0; i < count; i++) {
        int len = snprintf(buffer, sizeof(buffer), "record_id_%lld", (long long)i);
        char *str = (char *)malloc(len + 1);
        memcpy(str, buffer, len + 1);
        total_len += len;
        free(str);
    }
    return total_len;
}

int main() {
    int64_t count = 50000;
    int64_t res = run_string_bench(count);
    printf("String Benchmark Complete: total_len=%lld\n", (long long)res);
    return 0;
}
