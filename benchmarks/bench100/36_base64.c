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

static const char b64[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
int main() {
    int len = 2000000;
    uint8_t* raw = (uint8_t*)malloc(len);
    for (int i = 0; i < len; i++) raw[i] = (uint8_t)(i * 37 + 13);
    int out_len = ((len + 2) / 3) * 4;
    char* encoded = (char*)malloc(out_len + 4);
    double t0 = get_ms();
    int p = 0;
    for (int i = 0; i < len; i += 3) {
        uint32_t val = (raw[i] << 16) | (raw[i+1] << 8) | raw[i+2];
        encoded[p++] = b64[(val >> 18) & 63];
        encoded[p++] = b64[(val >> 12) & 63];
        encoded[p++] = b64[(val >> 6) & 63];
        encoded[p++] = b64[val & 63];
    }
    uint64_t hash = 0;
    for (int i = 0; i < p; i++) hash = hash * 31 + encoded[i];
    printf("[RESULT] Compute: %.2f ms, Hash: %llu\n", get_ms()-t0, hash);
    free(raw); free(encoded);
    return 0;
}
