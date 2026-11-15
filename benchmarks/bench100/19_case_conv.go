package main
import ("fmt";"time")
func main() {
    size := 10000000
    buf := make([]byte, size)
    for i := range buf { buf[i] = byte(97 + (i % 26)) }
    t0 := time.Now()
    for j := 0; j < size; j++ {
        c := buf[j]
        if c >= 97 && c <= 122 { buf[j] = c - 32 }
    }
    count := 0
    for _, c := range buf { if c == 65 { count++ } }
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, CountA: %d\n", e, count)
}
