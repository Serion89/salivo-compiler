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
    int size = 10000000;
    char* b = (char*)malloc(size);
    for (int i = 0; i < size; i++) b[i] = (char)(97 + (i % 26));
    double t0 = get_ms();
    for (int j = 0; j < size; j++) { if (b[j] >= 'a' && b[j] <= 'z') b[j] -= 32; }
    int count = 0;
    for (int k = 0; k < size; k++) if (b[k] == 'A') count++;
    printf("[RESULT] Compute: %.2f ms, CountA: %d\n", get_ms()-t0, count);
    free(b);
    return 0;
}
