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
    int steps = 500000; double dt = 0.01;
    double t0 = get_ms();
    double x = 0.0, y = 1.0, vx = 0.5, vy = 0.0;
    for (int i = 0; i < steps; i++) {
        double r2 = x*x + y*y + 0.1;
        double f = -1.0 / (r2 * r2);
        vx += f * x * dt; vy += f * y * dt;
        x += vx * dt; y += vy * dt;
    }
    printf("[RESULT] Compute: %.2f ms, Pos: %.6f\n", get_ms()-t0, x);
    return 0;
}
