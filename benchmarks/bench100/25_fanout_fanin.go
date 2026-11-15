package main
import ("fmt";"sync";"time")
func heavyWork(id int) int64 {
    res := int64(id)
    for k := int64(0); k < 100000; k++ {
        res = (res*33 + k) & 2147483647
    }
    return res
}
func main() {
    workers := 500
    resList := make([]int64, workers)
    var wg sync.WaitGroup
    wg.Add(workers)
    t0 := time.Now()
    for i := 0; i < workers; i++ {
        idx := i
        go func() {
            defer wg.Done()
            resList[idx] = heavyWork(idx)
        }()
    }
    wg.Wait()
    var total int64
    for _, v := range resList { total ^= v }
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Hash: %d\n", e, total)
}
