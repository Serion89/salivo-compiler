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

#define V 4000
static int dist[V];
static uint8_t visited[V];
int main() {
    double t0 = get_ms();
    for (int i = 0; i < V; i++) { dist[i] = 2000000000; visited[i] = 0; }
    dist[0] = 0;
    for (int count = 0; count < V - 1; count++) {
        int min_d = 2000000000, u = -1;
        for (int v = 0; v < V; v++) {
            if (!visited[v] && dist[v] <= min_d) { min_d = dist[v]; u = v; }
        }
        if (u == -1 || min_d == 2000000000) break;
        visited[u] = 1;
        // synthetic edges to (u+1)%V, (u+7)%V, (u+31)%V
        int targets[3] = { (u + 1) % V, (u + 7) % V, (u + 31) % V };
        int weights[3] = { 10 + (u & 15), 25 + (u & 31), 50 + (u & 63) };
        for (int k = 0; k < 3; k++) {
            int v = targets[k], w = weights[k];
            if (!visited[v] && dist[u] + w < dist[v]) dist[v] = dist[u] + w;
        }
    }
    int64_t total = 0;
    for (int i = 0; i < V; i++) total += (dist[i] < 2000000000 ? dist[i] : 0);
    printf("[RESULT] Compute: %.2f ms, TotalDist: %lld\n", get_ms()-t0, total);
    return 0;
}
