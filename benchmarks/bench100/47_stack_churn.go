
package main
import (
    "fmt"
    "time"
)
const STACK_CAP = 10000
func main() {
    ops := 5000000
    stack := make([]int64, STACK_CAP)
    sp := 0
    t0 := time.Now()
    checksum := int64(0)
    for i := 0; i < ops; i++ {
        if (i&3) != 0 && sp < STACK_CAP {
            stack[sp] = int64(i); sp++
        } else if sp > 0 {
            sp--; checksum ^= stack[sp]
        }
    }
    for sp > 0 { sp--; checksum ^= stack[sp] }
    ms := float64(time.Since(t0).Microseconds()) / 1000.0
    fmt.Printf("[RESULT] Compute: %.2f ms, Checksum: %d\n", ms, checksum)
}
