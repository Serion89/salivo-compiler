package main
import ("fmt";"time")
func siftDown(arr []int64, root, end int) {
    for root*2+1 <= end {
        child := root*2 + 1
        if child+1 <= end && arr[child] < arr[child+1] { child++ }
        if arr[root] < arr[child] {
            arr[root], arr[child] = arr[child], arr[root]
            root = child
        } else { break }
    }
}
func main() {
    n := 100000
    arr := make([]int64, n)
    var seed int64 = 987654321
    for i := 0; i < n; i++ {
        seed = (seed*1103515245 + 12345) & 2147483647
        arr[i] = seed
    }
    t0 := time.Now()
    for start := (n - 2) / 2; start >= 0; start-- { siftDown(arr, start, n-1) }
    for end := n - 1; end > 0; end-- {
        arr[end], arr[0] = arr[0], arr[end]
        siftDown(arr, 0, end-1)
    }
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Checksum: %d\n", e, arr[0])
}
