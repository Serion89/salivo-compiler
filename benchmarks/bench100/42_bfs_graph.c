#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <string.h>
#include <math.h>
#include <windows.h>
static int64_t get_ns() {
    static LARGE_INTEGER f; static int init=0;
    if(!init){ QueryPerformanceFrequency(&f); init=1; }
    LARGE_INTEGER c; QueryPerformanceCounter(&c);
    return (int64_t)((double)c.QuadPart * 1e9 / (double)f.QuadPart);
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
    // Target >= 50 ms (~0.07 ms/rep)
    int reps = 900;
    int64_t t0 = get_ns();
    int base_v = 0, prev_v = 0, bad = 0;
    int64_t base_s = 0, prev_s = 0;
    for (int rep = 0; rep < reps; rep++) {
        for (int i = 0; i < NODES; i++) dist[i] = -1;
        int head = 0, tail = 0;
        queue[tail++] = 0;
        // Anti-fold: seed dist[0] with runtime ((prev_v - base_v) + (prev_s - base_s) == 0)
        dist[0] = (int)((prev_v - base_v) + (prev_s - base_s));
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
        if (rep == 0) { base_v = visited; base_s = sum_dist; }
        else if (visited != base_v || sum_dist != base_s) bad = 1;
        prev_v = visited;
        prev_s = sum_dist;
    }
    int visited = bad ? -1 : base_v;
    int64_t sum_dist = bad ? -1 : base_s;
    int64_t ns = get_ns() - t0;
    printf("[RESULT] Compute: %.2f ms, Visited: %d, SumDist: %lld, ns: %lld, reps: %d\n", ((double)ns / (double)reps) / 1e6, visited, (long long)sum_dist, (long long)ns, reps);
    return 0;
}
