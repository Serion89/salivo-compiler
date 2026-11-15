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

static int tak(int x, int y, int z) {
    if (y < x) return tak(tak(x - 1, y, z), tak(y - 1, z, x), tak(z - 1, x, y));
    return z;
}
int main() {
    double t0 = get_ms();
    int sum = 0;
    for(int i = 0; i < 500; i++) sum += tak(18, 12, 6);
    printf("[RESULT] Compute: %.2f ms, Checksum: %d\n", get_ms()-t0, sum);
    return 0;
}
