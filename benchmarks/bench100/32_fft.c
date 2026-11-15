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

#define N 16384
#define PI 3.14159265358979323846
static double rex[N], imx[N];
int main() {
    for (int i = 0; i < N; i++) { rex[i] = cos(i * 0.1); imx[i] = sin(i * 0.1); }
    double t0 = get_ms();
    // Bit reversal
    int j = 0;
    for (int i = 0; i < N - 1; i++) {
        if (i < j) {
            double tr = rex[i]; rex[i] = rex[j]; rex[j] = tr;
            double ti = imx[i]; imx[i] = imx[j]; imx[j] = ti;
        }
        int k = N >> 1;
        while (k <= j) { j -= k; k >>= 1; }
        j += k;
    }
    // Cooley-Tukey
    for (int len = 2; len <= N; len <<= 1) {
        double ang = -2.0 * PI / len;
        double wlen_r = cos(ang), wlen_i = sin(ang);
        for (int i = 0; i < N; i += len) {
            double w_r = 1.0, w_i = 0.0;
            for (int k = 0; k < len / 2; k++) {
                double u_r = rex[i + k], u_i = imx[i + k];
                double v_r = rex[i + k + len/2] * w_r - imx[i + k + len/2] * w_i;
                double v_i = rex[i + k + len/2] * w_i + imx[i + k + len/2] * w_r;
                rex[i + k] = u_r + v_r; imx[i + k] = u_i + v_i;
                rex[i + k + len/2] = u_r - v_r; imx[i + k + len/2] = u_i - v_i;
                double nw_r = w_r * wlen_r - w_i * wlen_i;
                w_i = w_r * wlen_i + w_i * wlen_r;
                w_r = nw_r;
            }
        }
    }
    double norm = 0.0;
    for (int i = 0; i < N; i++) norm += rex[i]*rex[i] + imx[i]*imx[i];
    printf("[RESULT] Compute: %.2f ms, Norm: %.2f\n", get_ms()-t0, norm);
    return 0;
}
