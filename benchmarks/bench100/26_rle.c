#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <windows.h>
static double ms() { static LARGE_INTEGER f; static int init=0; if(!init){QueryPerformanceFrequency(&f);init=1;} LARGE_INTEGER c; QueryPerformanceCounter(&c); return (double)c.QuadPart/(double)f.QuadPart*1000.0; }
int main() {
    int sz = 1024*1024;
    unsigned char* data = (unsigned char*)malloc(sz);
    for (int i = 0; i < sz; i++) data[i] = (unsigned char)(i % 5 < 3 ? 'A' : 'A' + (i % 26));
    unsigned char* enc = (unsigned char*)malloc(sz * 2);
    double t0 = ms();
    int ep = 0;
    for (int i = 0; i < sz; ) {
        unsigned char ch = data[i]; int run = 1;
        while (i + run < sz && data[i+run] == ch && run < 255) run++;
        enc[ep++] = ch; enc[ep++] = (unsigned char)run;
        i += run;
    }
    unsigned char* dec = (unsigned char*)malloc(sz);
    int dp = 0;
    for (int i = 0; i < ep; i += 2) { for (int j = 0; j < enc[i+1]; j++) dec[dp++] = enc[i]; }
    int ok = (dp == sz) && (memcmp(data, dec, sz) == 0);
    printf("[RESULT] Compute: %.2f ms, Original: %d, Encoded: %d, Match: %s\n", ms()-t0, sz, ep, ok?"true":"false");
    free(data); free(enc); free(dec);
}
