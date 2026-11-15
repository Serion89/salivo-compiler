#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <string.h>
#include <math.h>
#include <windows.h>
static double get_ms() {
    static LARGE_INTEGER f; static int init=0;
    if(!init){ QueryPerformanceFrequency(&f); init=1; }
    LARGE_INTEGER c; QueryPerformanceCounter(&c);
    return (double)c.QuadPart / (double)f.QuadPart * 1000.0;
}

int main() {
    int len = 10000000;
    uint8_t* buf = (uint8_t*)malloc(len);
    for (int i = 0; i < len; i++) buf[i] = (uint8_t)((i * 37 + i / 100) & 255);
    int64_t freq[256] = {0};
    double t0 = get_ms();
    for (int i = 0; i < len; i++) freq[buf[i]]++;
    int64_t checksum = 0;
    for (int i = 0; i < 256; i++) checksum = checksum * 33 + freq[i];
    printf("[RESULT] Compute: %.2f ms, Checksum: %lld\n", get_ms()-t0, checksum);
    free(buf);
    return 0;
}
