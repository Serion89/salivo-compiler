
package main
import (
    "fmt"
    "time"
)
func main() {
    n := int64(10000000)
    sum, c := 0.0, 0.0
    t0 := time.Now()
    for i := int64(1); i <= n; i++ {
        x := 1.0 / float64(i&1023)
        if (i & 1023) == 0 { x = 0.001 }
        y := x - c
        t := sum + y
        c = (t - sum) - y
        sum = t
    }
    ms := float64(time.Since(t0).Microseconds()) / 1000.0
    fmt.Printf("[RESULT] Compute: %.2f ms, Sum: %.6f\n", ms, sum)
}
