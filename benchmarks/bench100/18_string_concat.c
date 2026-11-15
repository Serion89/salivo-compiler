#include <stdio.h>
#include <stdlib.h>
#include <windows.h>
static double ms() { static LARGE_INTEGER f; static int init=0; if(!init){QueryPerformanceFrequency(&f);init=1;} LARGE_INTEGER c; QueryPerformanceCounter(&c); return (double)c.QuadPart/(double)f.QuadPart*1000.0; }
int main() {
    int n = 100000;
    double t0 = ms();
    size_t cap = n * 12 + 1;
    char* buf = (char*)malloc(cap); buf[0] = 0;
    size_t pos = 0;
    for (int i = 0; i < n; i++) pos += sprintf(buf + pos, "item_%d,", i);
    long count = 0;
    for (size_t i = 0; i < pos; i++) if (buf[i] == ',') count++;
    printf("[RESULT] Compute: %.2f ms, Length: %zu, Commas: %ld\n", ms()-t0, pos, count);
    free(buf);
}
