#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <string.h>
#include <windows.h>
static double get_ms() {
    static LARGE_INTEGER f; static int init=0;
    if(!init){ QueryPerformanceFrequency(&f); init=1; }
    LARGE_INTEGER c; QueryPerformanceCounter(&c);
    return (double)c.QuadPart / (double)f.QuadPart * 1000.0;
}

int main() {
    int size = 10000000;
    unsigned char* b = (unsigned char*)malloc(size);
    for (int i = 0; i < size; i++) b[i] = (unsigned char)(i & 255);
    double t0 = get_ms();
    uint32_t crc = 0xFFFFFFFF;
    for (int j = 0; j < size; j++) {
        crc ^= b[j];
        for (int k = 0; k < 8; k++) crc = (crc & 1) ? ((crc >> 1) ^ 0xEDB88320) : (crc >> 1);
    }
    crc = ~crc;
    printf("[RESULT] Compute: %.2f ms, CRC: %u\n", get_ms()-t0, crc);
    free(b);
    return 0;
}
