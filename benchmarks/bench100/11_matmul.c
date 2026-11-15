#include <stdio.h>
#include <stdlib.h>
#include <windows.h>
static double ms() { static LARGE_INTEGER f; static int init=0; if(!init){QueryPerformanceFrequency(&f);init=1;} LARGE_INTEGER c; QueryPerformanceCounter(&c); return (double)c.QuadPart/(double)f.QuadPart*1000.0; }
int main() {
    int N = 512;
    double* A = (double*)calloc(N*N, sizeof(double));
    double* B = (double*)calloc(N*N, sizeof(double));
    double* C = (double*)calloc(N*N, sizeof(double));
    for (int i = 0; i < N*N; i++) { A[i] = (i % 100) * 0.01; B[i] = ((i+37) % 100) * 0.01; }
    double t0 = ms();
    for (int i = 0; i < N; i++)
        for (int k = 0; k < N; k++) {
            double a = A[i*N+k];
            for (int j = 0; j < N; j++)
                C[i*N+j] += a * B[k*N+j];
        }
    double checksum = 0; for (int i = 0; i < N*N; i++) checksum += C[i];
    printf("[RESULT] Compute: %.2f ms, Checksum: %.4f\n", ms()-t0, checksum);
    free(A); free(B); free(C);
}
