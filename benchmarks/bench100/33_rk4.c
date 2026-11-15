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
    int steps = 1000000;
    double dt = 0.001, x = 1.0, v = 0.0;
    double omega2 = 4.0, gamma_d = 0.01;
    double t0 = get_ms();
    double sum_x = 0.0;
    for (int i = 0; i < steps; i++) {
        double k1_x = v;
        double k1_v = -omega2 * x - gamma_d * v;
        double x_half = x + 0.5 * dt * k1_x;
        double v_half = v + 0.5 * dt * k1_v;
        double k2_x = v_half;
        double k2_v = -omega2 * x_half - gamma_d * v_half;
        double x_half2 = x + 0.5 * dt * k2_x;
        double v_half2 = v + 0.5 * dt * k2_v;
        double k3_x = v_half2;
        double k3_v = -omega2 * x_half2 - gamma_d * v_half2;
        double x_full = x + dt * k3_x;
        double v_full = v + dt * k3_v;
        double k4_x = v_full;
        double k4_v = -omega2 * x_full - gamma_d * v_full;
        x += (dt / 6.0) * (k1_x + 2.0*k2_x + 2.0*k3_x + k4_x);
        v += (dt / 6.0) * (k1_v + 2.0*k2_v + 2.0*k3_v + k4_v);
        sum_x += x;
    }
    printf("[RESULT] Compute: %.2f ms, X: %.4f, SumX: %.2f\n", get_ms()-t0, x, sum_x);
    return 0;
}
