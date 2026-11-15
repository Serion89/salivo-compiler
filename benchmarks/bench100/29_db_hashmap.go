package main
import ("fmt";"time")
func main() {
    n := 500000
    t0 := time.Now()
    m := make(map[string]int64, n)
    for i := 0; i < n; i++ { m[fmt.Sprintf("key_%d", i)] = int64(i) * 7 }
    var sum int64
    for i := 0; i < n; i++ { sum += m[fmt.Sprintf("key_%d", i)] }
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Checksum: %d\n", e, sum)
}
