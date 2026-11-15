package main
import ("fmt";"sync";"time")
func worker(id int) int64 {
    var acc int64
    for i := 0; i < 50000; i++ { acc += int64(i ^ id) }
    return acc
}
func main() {
    n := 1000
    results := make([]int64, n)
    var wg sync.WaitGroup
    wg.Add(n)
    t0 := time.Now()
    for i := 0; i < n; i++ {
        idx := i
        go func() {
            defer wg.Done()
            results[idx] = worker(idx)
        }()
    }
    wg.Wait()
    var sum int64
    for _, v := range results { sum += v }
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Checksum: %d\n", e, sum)
}
