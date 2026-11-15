#include <stdio.h>
#include <stdlib.h>
#include <windows.h>
static double ms() { static LARGE_INTEGER f; static int init=0; if(!init){QueryPerformanceFrequency(&f);init=1;} LARGE_INTEGER c; QueryPerformanceCounter(&c); return (double)c.QuadPart/(double)f.QuadPart*1000.0; }
int main() {
    int n = 500000; long total = 0;
    double t0 = ms();
    for (int i = 0; i < n; i++) {
        char* p = (char*)malloc(256);
        p[0] = (char)(i & 0xFF); p[255] = (char)((i >> 8) & 0xFF);
        total += p[0] + p[255];
        free(p);
    }
    printf("[RESULT] Compute: %.2f ms, Checksum: %ld\n", ms()-t0, total);
}
