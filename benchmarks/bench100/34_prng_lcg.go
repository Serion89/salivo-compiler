
package main
import (
    "fmt"
    "time"
)
func main() {
    n := int64(50000000)
    state := uint64(0x853c49e6748fea9b)
    t0 := time.Now()
    xor_sum := uint64(0)
    for i := int64(0); i < n; i++ {
        state = state*6364136223846793005 + 1442695040888963407
        xor_sum ^= state
    }
    ms := float64(time.Since(t0).Microseconds()) / 1000.0
    fmt.Printf("[RESULT] Compute: %.2f ms, Xor: %d\n", ms, xor_sum)
}
