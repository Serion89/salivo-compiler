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
    int len = 20000000;
    uint8_t* buf = (uint8_t*)malloc(len);
    for (int i = 0; i < len; i++) buf[i] = (uint8_t)(i & 255);
    uint8_t key[8] = { 0x5A, 0xA5, 0x3C, 0xC3, 0x0F, 0xF0, 0x69, 0x96 };
    double t0 = get_ms();
    // Encrypt
    for (int i = 0; i < len; i++) buf[i] ^= key[i & 7];
    // Decrypt
    for (int i = 0; i < len; i++) buf[i] ^= key[i & 7];
    uint64_t sum = 0;
    for (int i = 0; i < len; i++) sum += buf[i];
    printf("[RESULT] Compute: %.2f ms, Sum: %llu\n", get_ms()-t0, sum);
    free(buf);
    return 0;
}
