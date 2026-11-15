#include <stdio.h>
#include <stdlib.h>
#include <windows.h>
static double ms() { static LARGE_INTEGER f; static int init=0; if(!init){QueryPerformanceFrequency(&f);init=1;} LARGE_INTEGER c; QueryPerformanceCounter(&c); return (double)c.QuadPart/(double)f.QuadPart*1000.0; }
int main() {
    int W=1024, H=1024;
    unsigned char* src = (unsigned char*)malloc(W*H);
    unsigned char* dst = (unsigned char*)malloc(W*H);
    for (int i = 0; i < W*H; i++) src[i] = (unsigned char)(i % 256);
    double t0 = ms();
    for (int y = 1; y < H-1; y++) for (int x = 1; x < W-1; x++) {
        int sum = 0;
        for (int dy = -1; dy <= 1; dy++) for (int dx = -1; dx <= 1; dx++) sum += src[(y+dy)*W+(x+dx)];
        dst[y*W+x] = (unsigned char)(sum / 9);
    }
    long check = 0; for (int i = 0; i < W*H; i++) check += dst[i];
    printf("[RESULT] Compute: %.2f ms, Pixels: %d, Checksum: %ld\n", ms()-t0, W*H, check);
    free(src); free(dst);
}
