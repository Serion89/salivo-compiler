
package main
import (
    "fmt"
    "math"
    "time"
)
func main() {
    n := 1000000
    vx := make([]float64, n)
    vy := make([]float64, n)
    vz := make([]float64, n)
    for i := 0; i < n; i++ {
        vx[i] = float64(i&127) + 1.0
        vy[i] = float64((i*3)&127) + 1.0
        vz[i] = float64((i*7)&127) + 1.0
    }
    t0 := time.Now()
    sum_len := 0.0
    for i := 0; i < n; i++ {
        d2 := vx[i]*vx[i] + vy[i]*vy[i] + vz[i]*vz[i]
        inv_len := 1.0 / math.Sqrt(d2)
        vx[i] *= inv_len; vy[i] *= inv_len; vz[i] *= inv_len
        sum_len += vx[i] + vy[i] + vz[i]
    }
    ms := float64(time.Since(t0).Microseconds()) / 1000.0
    fmt.Printf("[RESULT] Compute: %.2f ms, Sum: %.2f\n", ms, sum_len)
}
