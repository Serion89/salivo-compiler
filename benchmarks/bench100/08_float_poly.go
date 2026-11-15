package main
import ("fmt";"time")
func main() {
    n := 5000000; var sum float64
    pi := 3.141592653589793
    t0 := time.Now()
    for i := 1; i <= n; i++ {
        x := float64(i)
        sum += x*x + x/pi + 1.0/(x+1.0)
    }
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Checksum: %.6f\n", e, sum)
}
