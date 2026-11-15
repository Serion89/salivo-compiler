package main
import ("fmt";"time")
func partition(arr []int64, low, high int) int {
    pivot := arr[high]
    i := low - 1
    for j := low; j < high; j++ {
        if arr[j] <= pivot {
            i++
            arr[i], arr[j] = arr[j], arr[i]
        }
    }
    arr[i+1], arr[high] = arr[high], arr[i+1]
    return i + 1
}
func qsort(arr []int64, low, high int) {
    if low < high {
        p := partition(arr, low, high)
        qsort(arr, low, p-1)
        qsort(arr, p+1, high)
    }
}
func main() {
    n := 200000
    arr := make([]int64, n)
    var seed int64 = 123456789
    for i := 0; i < n; i++ {
        seed = (seed*1103515245 + 12345) & 2147483647
        arr[i] = seed
    }
    t0 := time.Now()
    qsort(arr, 0, n-1)
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Checksum: %d\n", e, arr[0])
}
