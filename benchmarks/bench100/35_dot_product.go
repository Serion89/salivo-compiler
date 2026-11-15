
package main
import (
    "fmt"
    "time"
)
func main() {
    n := 10000000
    a := make([]float64, n)
    b := make([]float64, n)
    for i := 0; i < n; i++ {
        a[i] = float64(i&127) * 0.125
        b[i] = float64((i+3)&127) * 0.0625
    }
    t0 := time.Now()
    dot := 0.0
    for i := 0; i < n; i++ {
        dot += a[i] * b[i]
    }
    ms := float64(time.Since(t0).Microseconds()) / 1000.0
    fmt.Printf("[RESULT] Compute: %.2f ms, Dot: %.2f\n", ms, dot)
}
