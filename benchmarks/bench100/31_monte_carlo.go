
package main
import (
    "fmt"
    "time"
)
func main() {
    n := int64(10000000)
    seed := uint64(123456789)
    t0 := time.Now()
    inCircle := int64(0)
    for i := int64(0); i < n; i++ {
        seed = seed*6364136223846793005 + 1442695040888963407
        x := float64(seed&0xFFFF) / 65535.0
        seed = seed*6364136223846793005 + 1442695040888963407
        y := float64(seed&0xFFFF) / 65535.0
        if x*x+y*y <= 1.0 { inCircle++ }
    }
    pi := 4.0 * float64(inCircle) / float64(n)
    ms := float64(time.Since(t0).Microseconds()) / 1000.0
    fmt.Printf("[RESULT] Compute: %.2f ms, Pi: %.6f, InCircle: %d\n", ms, pi, inCircle)
}
