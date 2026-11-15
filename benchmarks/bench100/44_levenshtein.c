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

#define PAIRS 1000
#define LEN 32
static int dp[LEN + 1][LEN + 1];
int main() {
    char s1[LEN], s2[LEN];
    double t0 = get_ms();
    int64_t total_dist = 0;
    for (int p = 0; p < PAIRS; p++) {
        for (int i = 0; i < LEN; i++) {
            s1[i] = 'A' + ((p * 7 + i * 13) % 26);
            s2[i] = 'A' + ((p * 11 + i * 17) % 26);
        }
        for (int i = 0; i <= LEN; i++) dp[i][0] = i;
        for (int j = 0; j <= LEN; j++) dp[0][j] = j;
        for (int i = 1; i <= LEN; i++) {
            for (int j = 1; j <= LEN; j++) {
                int cost = (s1[i-1] == s2[j-1]) ? 0 : 1;
                int del = dp[i-1][j] + 1;
                int ins = dp[i][j-1] + 1;
                int sub = dp[i-1][j-1] + cost;
                int min_v = del < ins ? del : ins;
                dp[i][j] = min_v < sub ? min_v : sub;
            }
        }
        total_dist += dp[LEN][LEN];
    }
    printf("[RESULT] Compute: %.2f ms, TotalDist: %lld\n", get_ms()-t0, total_dist);
    return 0;
}
