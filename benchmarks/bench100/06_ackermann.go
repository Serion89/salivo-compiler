package main
import ("fmt";"time")
func ack(m, n int) int {
    if m == 0 { return n + 1 }
    if n == 0 { return ack(m-1, 1) }
    return ack(m-1, ack(m, n-1))
}
func main() {
    t0 := time.Now()
    res := ack(3, 11)
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Ack: %d\n", e, res)
}
