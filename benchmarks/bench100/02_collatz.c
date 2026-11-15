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
    int64_t limit = 3000000, max_steps = 0, max_num = 0;
    double t0 = get_ms();
    for (int64_t i = 1; i <= limit; i++) {
        int64_t n = i; int steps = 0;
        while (n != 1) {
            if ((n & 1) == 0) n /= 2; else n = 3*n + 1;
            steps++;
        }
        if (steps > max_steps) { max_steps = steps; max_num = i; }
    }
    printf("[RESULT] Compute: %.2f ms, Num: %lld, Steps: %lld\n", get_ms()-t0, max_num, max_steps);
    return 0;
}
