package main
import ("fmt";"time")
func main() {
    n := 2000000
    v := make([]int64, 0, 16)
    t0 := time.Now()
    for i := 0; i < n; i++ {
        v = append(v, int64(i*5))
    }
    var sum int64
    for j := 0; j < 1000; j++ {
        sum += v[j*2000]
    }
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Len: %d, Sum: %d\n", e, len(v), sum)
}
