
package main
import (
    "fmt"
    "time"
)
func main() {
    n := 100000
    a := make([]int64, n)
    b := make([]int64, n)
    for i := 0; i < n; i++ { a[i] = (int64(i) * 2654435761) & 0xFFFFFF }
    t0 := time.Now()
    for width := 1; width < n; width <<= 1 {
        for i := 0; i < n; i += 2 * width {
            left := i
            mid := i + width
            if mid > n { mid = n }
            right := i + 2*width
            if right > n { right = n }
            l, r, k := left, mid, left
            for l < mid && r < right {
                if a[l] <= a[r] { b[k] = a[l]; l++ } else { b[k] = a[r]; r++ }
                k++
            }
            for l < mid { b[k] = a[l]; l++; k++ }
            for r < right { b[k] = a[r]; r++; k++ }
        }
        copy(a, b)
    }
    checksum := a[0] + a[n/2] + a[n-1]
    ms := float64(time.Since(t0).Microseconds()) / 1000.0
    fmt.Printf("[RESULT] Compute: %.2f ms, Checksum: %d\n", ms, checksum)
}
