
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
    t0 := time.Now()
    dist := make([]int32, NODES)
    for i := range dist { dist[i] = -1 }
    queue := make([]int, NODES)
    head, tail := 0, 0
    queue[tail] = 0; tail++
    dist[0] = 0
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
    ms := float64(time.Since(t0).Microseconds()) / 1000.0
    fmt.Printf("[RESULT] Compute: %.2f ms, Visited: %d, SumDist: %d\n", ms, visited, sumDist)
}
