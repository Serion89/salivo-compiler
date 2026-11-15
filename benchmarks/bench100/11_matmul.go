package main
import ("fmt";"time")
func main() {
    n := 300
    a := make([]int64, n*n)
    b := make([]int64, n*n)
    c := make([]int64, n*n)
    for i := range a { a[i] = 1; b[i] = 2 }
    t0 := time.Now()
    for i := 0; i < n; i++ {
        for k := 0; k < n; k++ {
            aik := a[i*n+k]
            for j := 0; j < n; j++ {
                c[i*n+j] += aik * b[k*n+j]
            }
        }
    }
    var sum int64
    for _, v := range c { sum += v }
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Checksum: %d\n", e, sum)
}
