package main
import ("fmt";"time")
func main() {
    n := int64(10000000); var sum int64
    t0 := time.Now()
    for i := int64(0); i < n; i++ { sum += i*i + i*7 - i/3 }
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Checksum: %d\n", e, sum)
}
