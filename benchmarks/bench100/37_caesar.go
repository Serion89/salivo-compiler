
package main
import (
    "fmt"
    "time"
)
func main() {
    len_sz := 20000000
    buf := make([]byte, len_sz)
    for i := 0; i < len_sz; i++ { buf[i] = byte(i & 255) }
    key := []byte{0x5A, 0xA5, 0x3C, 0xC3, 0x0F, 0xF0, 0x69, 0x96}
    t0 := time.Now()
    for i := 0; i < len_sz; i++ { buf[i] ^= key[i&7] }
    for i := 0; i < len_sz; i++ { buf[i] ^= key[i&7] }
    sum := uint64(0)
    for _, b := range buf { sum += uint64(b) }
    ms := float64(time.Since(t0).Microseconds()) / 1000.0
    fmt.Printf("[RESULT] Compute: %.2f ms, Sum: %d\n", ms, sum)
}
