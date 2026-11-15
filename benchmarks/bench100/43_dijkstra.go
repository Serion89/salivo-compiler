
package main
import (
    "fmt"
    "time"
)
const V = 4000
func main() {
    t0 := time.Now()
    dist := make([]int32, V)
    visited := make([]bool, V)
    for i := range dist { dist[i] = 2000000000 }
    dist[0] = 0
    for count := 0; count < V-1; count++ {
        min_d := int32(2000000000)
        u := -1
        for v := 0; v < V; v++ {
            if !visited[v] && dist[v] <= min_d { min_d = dist[v]; u = v }
        }
        if u == -1 || min_d == 2000000000 { break }
        visited[u] = true
        targets := [3]int{(u + 1) % V, (u + 7) % V, (u + 31) % V}
        weights := [3]int32{10 + int32(u&15), 25 + int32(u&31), 50 + int32(u&63)}
        for k := 0; k < 3; k++ {
            v, w := targets[k], weights[k]
            if !visited[v] && dist[u]+w < dist[v] { dist[v] = dist[u] + w }
        }
    }
    total := int64(0)
    for _, d := range dist { if d < 2000000000 { total += int64(d) } }
    ms := float64(time.Since(t0).Microseconds()) / 1000.0
    fmt.Printf("[RESULT] Compute: %.2f ms, TotalDist: %d\n", ms, total)
}
