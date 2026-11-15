package main
import ("fmt";"time")
func main() {
    n := int64(20000000)
    t0 := time.Now()
    var x int64 = 123456789
    for i := int64(0); i < n; i++ {
        x ^= x << 13
        x ^= x >> 17
        x ^= x << 5
        x += i
    }
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, State: %d\n", e, x)
}
