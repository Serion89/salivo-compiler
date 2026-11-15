package main
import ("fmt";"time")
func fib(n int) int {
    if n <= 1 { return n }
    return fib(n-1) + fib(n-2)
}
func main() {
    t0 := time.Now()
    res := fib(40)
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Fib: %d\n", e, res)
}
