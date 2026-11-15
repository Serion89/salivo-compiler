
package main
import (
    "fmt"
    "time"
)
func main() {
    len_sz := 10000000
    buf := make([]byte, len_sz)
    for i := 0; i < len_sz; i++ { buf[i] = byte((i*37 + i/100) & 255) }
    var freq [256]int64
    t0 := time.Now()
    for _, b := range buf { freq[b]++ }
    checksum := int64(0)
    for _, f := range freq { checksum = checksum*33 + f }
    ms := float64(time.Since(t0).Microseconds()) / 1000.0
    fmt.Printf("[RESULT] Compute: %.2f ms, Checksum: %d\n", ms, checksum)
}
