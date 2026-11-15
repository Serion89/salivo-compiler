package main
import ("fmt";"time")
func main() {
    count := 6250000
    buf := make([]int64, count)
    for i := range buf { buf[i] = int64(i & 255) }
    t0 := time.Now()
    var sum int64
    for _, v := range buf { sum += v }
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Sum: %d\n", e, sum)
}
