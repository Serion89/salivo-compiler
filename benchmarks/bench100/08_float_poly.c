#include <stdio.h>
#include <windows.h>
static double ms() { static LARGE_INTEGER f; static int init=0; if(!init){QueryPerformanceFrequency(&f);init=1;} LARGE_INTEGER c; QueryPerformanceCounter(&c); return (double)c.QuadPart/(double)f.QuadPart*1000.0; }
int main() {
    int n = 5000000; double sum = 0.0;
    double t0 = ms();
    for (int i = 1; i <= n; i++) { double x = (double)i; sum += x*x + x/3.14159 + 1.0/(x+1.0); }
    printf("[RESULT] Compute: %.2f ms, Checksum: %.6f\n", ms()-t0, sum);
}
