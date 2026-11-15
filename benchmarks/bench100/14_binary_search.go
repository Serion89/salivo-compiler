package main
import ("fmt";"time")
func main() {
    n := 1000000
    arr := make([]int64, n)
    for i := 0; i < n; i++ { arr[i] = int64(i * 3) }
    queries := 5000000
    t0 := time.Now()
    found := 0
    for q := 0; q < queries; q++ {
        target := int64((q * 7) % (n * 3))
        low, high := 0, n-1
        for low <= high {
            mid := (low + high) / 2
            val := arr[mid]
            if val == target { found++; break }
            if val < target { low = mid + 1 } else { high = mid - 1 }
        }
    }
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Found: %d\n", e, found)
}
