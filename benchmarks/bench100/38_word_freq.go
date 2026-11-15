
package main
import (
    "fmt"
    "time"
)
func main() {
    n := 200000
    table_cap := 65536
    counts := make([]int64, table_cap)
    t0 := time.Now()
    for i := 0; i < n; i++ {
        h := uint32(5381)
        val := uint32(i) * 2654435761
        for k := 0; k < 6; k++ {
            h = ((h << 5) + h) + (val & 0xFF)
            val >>= 4
        }
        counts[h&(uint32(table_cap)-1)]++
    }
    non_zero := 0
    total := int64(0)
    for _, c := range counts {
        if c > 0 { non_zero++; total += c }
    }
    ms := float64(time.Since(t0).Microseconds()) / 1000.0
    fmt.Printf("[RESULT] Compute: %.2f ms, NonZero: %d, Total: %d\n", ms, non_zero, total)
}
