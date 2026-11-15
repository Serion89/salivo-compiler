#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <ctype.h>

long long process_strings(long long iterations) {
    long long checksum = 0;
    char raw[64];
    char cleaned[64];
    for (long long i = 0; i < iterations; i++) {
        snprintf(raw, sizeof(raw), "   user_node_%lld   ", i);
        // Trim
        char* start = raw;
        while (*start == ' ') start++;
        char* end = start + strlen(start) - 1;
        while (end > start && *end == ' ') end--;
        int len = (int)(end - start + 1);
        for (int j = 0; j < len; j++) {
            cleaned[j] = (char)toupper((unsigned char)start[j]);
        }
        cleaned[len] = '\0';
        checksum += len;
    }
    return checksum;
}

int main() {
    long long sum = process_strings(100000);
    printf("Processed 100,000 strings, checksum = %lld\n", sum);
    return 0;
}
