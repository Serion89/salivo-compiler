
package main
import (
    "fmt"
    "time"
)
const CAP = 256
func main() {
    ops := 100000
    var keys, vals [CAP]int32
    size := 0
    t0 := time.Now()
    hits, misses := int64(0), int64(0)
    for i := 0; i < ops; i++ {
        key := int32((i*37 + (i/10)*13) % 500)
        found := -1
        for k := 0; k < size; k++ {
            if keys[k] == key { found = k; break }
        }
        if found != -1 {
            hits++
            k_val, v_val := keys[found], vals[found]
            for k := found; k > 0; k-- { keys[k] = keys[k-1]; vals[k] = vals[k-1] }
            keys[0] = k_val; vals[0] = v_val
        } else {
            misses++
            if size < CAP { size++ }
            for k := size - 1; k > 0; k-- { keys[k] = keys[k-1]; vals[k] = vals[k-1] }
            keys[0] = key; vals[0] = int32(i)
        }
    }
    ms := float64(time.Since(t0).Microseconds()) / 1000.0
    fmt.Printf("[RESULT] Compute: %.2f ms, Hits: %d, Misses: %d\n", ms, hits, misses)
}
