package main
import ("fmt";"time")
func main() {
    n := 500000
    // Target >= 50 ms (~0.02 ms/rep)
    reps := 3000
    t0 := time.Now()
    var base, prev int64
    bad := false
    for rep := 0; rep < reps; rep++ {
        // Anti-fold: carry runtime (prev - base == 0) into seed outside hot loop
        h0 := int64(5381) + (prev - base)
        var cur int64
        for i := 0; i < n; i++ {
            h := h0 + int64(i)
            for j := 0; j < 50; j++ {
                h = (h << 5) + h + 65
            }
            cur ^= h
        }
        if rep == 0 {
            base = cur
        } else if cur != base {
            bad = true
        }
        prev = cur
    }
    total := base
    if bad {
        total = -1
    }
    ns := time.Since(t0).Nanoseconds()
    e := float64(ns) / float64(reps) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Hash: %d, ns: %d, reps: %d\n", e, total, ns, reps)
}
