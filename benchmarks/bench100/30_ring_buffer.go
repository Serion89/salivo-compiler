package main
import ("fmt";"time")
func main() {
    cap := 65536
    mask := cap - 1
    ring := make([]int64, cap)
    n := 1000000
    t0 := time.Now()
    head, tail := 0, 0
    var sum int64
    for i := 0; i < n; i++ {
        ring[head&mask] = int64(i)
        head++
        if head-tail >= 16 {
            sum += ring[tail&mask]
            tail++
        }
    }
    for tail < head {
        sum += ring[tail&mask]
        tail++
    }
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Checksum: %d\n", e, sum)
}
