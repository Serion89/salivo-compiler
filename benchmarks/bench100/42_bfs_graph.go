
package main
import (
    "fmt"
    "time"
)
const NODES = 20000
const EDGES_PER_NODE = 4
func main() {
    adj := make([][EDGES_PER_NODE]int, NODES)
    for i := 0; i < NODES; i++ {
        for k := 0; k < EDGES_PER_NODE; k++ { adj[i][k] = (i*7 + k*13 + 1) % NODES }
    }
    // Target >= 50 ms (~0.07 ms/rep)
    reps := 900
    t0 := time.Now()
    dist := make([]int32, NODES)
    queue := make([]int, NODES)
    baseV, prevV := 0, 0
    var baseS, prevS int64
    bad := false
    for rep := 0; rep < reps; rep++ {
        for i := range dist { dist[i] = -1 }
        head, tail := 0, 0
        queue[tail] = 0; tail++
        // Anti-fold: seed dist[0] with runtime ((prevV - baseV) + int(prevS - baseS) == 0)
        dist[0] = int32(prevV-baseV) + int32(prevS-baseS)
        visited := 0
        for head < tail {
            u := queue[head]; head++
            visited++
            for k := 0; k < EDGES_PER_NODE; k++ {
                v := adj[u][k]
                if dist[v] == -1 {
                    dist[v] = dist[u] + 1
                    queue[tail] = v; tail++
                }
            }
        }
        sumDist := int64(0)
        for _, d := range dist { if d > 0 { sumDist += int64(d) } }
        if rep == 0 {
            baseV, baseS = visited, sumDist
        } else if visited != baseV || sumDist != baseS {
            bad = true
        }
        prevV, prevS = visited, sumDist
    }
    visited, sumDist := baseV, baseS
    if bad { visited, sumDist = -1, -1 }
    ns := time.Since(t0).Nanoseconds()
    ms := float64(ns) / float64(reps) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Visited: %d, SumDist: %d, ns: %d, reps: %d\n", ms, visited, sumDist, ns, reps)
}
