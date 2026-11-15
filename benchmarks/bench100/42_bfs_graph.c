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

#define NODES 20000
#define EDGES_PER_NODE 4
static int adj[NODES][EDGES_PER_NODE];
static int dist[NODES];
static int queue[NODES];
int main() {
    for (int i = 0; i < NODES; i++) {
        for (int k = 0; k < EDGES_PER_NODE; k++) {
            adj[i][k] = (i * 7 + k * 13 + 1) % NODES;
        }
    }
    double t0 = get_ms();
    for (int i = 0; i < NODES; i++) dist[i] = -1;
    int head = 0, tail = 0;
    queue[tail++] = 0;
    dist[0] = 0;
    int visited = 0;
    while (head < tail) {
        int u = queue[head++];
        visited++;
        for (int k = 0; k < EDGES_PER_NODE; k++) {
            int v = adj[u][k];
            if (dist[v] == -1) {
                dist[v] = dist[u] + 1;
                queue[tail++] = v;
            }
        }
    }
    int64_t sum_dist = 0;
    for (int i = 0; i < NODES; i++) if (dist[i] > 0) sum_dist += dist[i];
    printf("[RESULT] Compute: %.2f ms, Visited: %d, SumDist: %lld\n", get_ms()-t0, visited, sum_dist);
    return 0;
}
