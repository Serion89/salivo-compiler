package main
import ("fmt";"time")
type Node struct {
    val int64
    left, right int64
}
func main() {
    n := 500000
    nodes := make([]Node, n)
    t0 := time.Now()
    for i := 0; i < n; i++ {
        nodes[i] = Node{val: int64(i * 3), left: int64(i / 2), right: int64(i * 2)}
    }
    var sum int64
    for i := 0; i < n; i++ { sum += nodes[i].val }
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Checksum: %d\n", e, sum)
}
