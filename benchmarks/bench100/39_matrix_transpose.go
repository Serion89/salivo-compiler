
package main
import (
    "fmt"
    "time"
)
const DIM = 512
func main() {
    m := make([]int64, DIM*DIM)
    for i := 0; i < DIM; i++ {
        for j := 0; j < DIM; j++ { m[i*DIM+j] = int64(i*DIM + j) }
    }
    t0 := time.Now()
    for p := 0; p < 10; p++ {
        for i := 0; i < DIM; i++ {
            for j := i + 1; j < DIM; j++ {
                m[i*DIM+j], m[j*DIM+i] = m[j*DIM+i], m[i*DIM+j]
            }
        }
    }
    trace := int64(0)
    for i := 0; i < DIM; i++ { trace += m[i*DIM+i] }
    ms := float64(time.Since(t0).Microseconds()) / 1000.0
    fmt.Printf("[RESULT] Compute: %.2f ms, Trace: %d\n", ms, trace)
}
