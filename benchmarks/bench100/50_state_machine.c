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
    int64_t n = 10000000;
    int state = 0;
    int64_t transitions[8] = {0};
    double t0 = get_ms();
    for (int64_t i = 0; i < n; i++) {
        int event = (i ^ (i >> 3)) & 3;
        transitions[state]++;
        switch (state) {
            case 0: state = (event == 0) ? 1 : 2; break;
            case 1: state = (event == 1) ? 3 : 0; break;
            case 2: state = (event == 2) ? 4 : 1; break;
            case 3: state = (event == 3) ? 5 : 2; break;
            case 4: state = (event == 0) ? 6 : 3; break;
            case 5: state = (event == 1) ? 7 : 4; break;
            case 6: state = (event == 2) ? 0 : 5; break;
            case 7: state = (event == 3) ? 2 : 6; break;
        }
    }
    int64_t checksum = 0;
    for (int k = 0; k < 8; k++) checksum = checksum * 37 + transitions[k];
    printf("[RESULT] Compute: %.2f ms, State: %d, Checksum: %lld\n", get_ms()-t0, state, checksum);
    return 0;
}
