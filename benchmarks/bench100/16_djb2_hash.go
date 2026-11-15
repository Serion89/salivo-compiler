package main
import ("fmt";"time")
func main() {
    n := 500000
    t0 := time.Now()
    var total int64
    for i := 0; i < n; i++ {
        h := int64(5381 + i)
        for j := 0; j < 50; j++ {
            h = (h << 5) + h + 65
        }
        total ^= h
    }
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Hash: %d\n", e, total)
}
