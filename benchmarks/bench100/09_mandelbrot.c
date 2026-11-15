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
    int w = 1500, h = 1500, max_iter = 500, count = 0;
    double t0 = get_ms();
    for (int y = 0; y < h; y++) {
        double ci = ((double)y * 2.0 / (double)h) - 1.0;
        for (int x = 0; x < w; x++) {
            double cr = ((double)x * 3.0 / (double)w) - 2.0;
            double zr = 0.0, zi = 0.0; int iter = 0;
            while (iter < max_iter) {
                double zr2 = zr*zr, zi2 = zi*zi;
                if (zr2 + zi2 > 4.0) break;
                zi = 2.0*zr*zi + ci; zr = zr2 - zi2 + cr; iter++;
            }
            if (iter == max_iter) count++;
        }
    }
    printf("[RESULT] Compute: %.2f ms, InSet: %d\n", get_ms()-t0, count);
    return 0;
}
