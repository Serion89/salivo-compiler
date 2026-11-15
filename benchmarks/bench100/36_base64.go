
package main
import (
    "fmt"
    "time"
)
const b64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
func main() {
    len_sz := 2000000
    raw := make([]byte, len_sz)
    for i := 0; i < len_sz; i++ { raw[i] = byte((i*37 + 13) & 255) }
    out_len := ((len_sz + 2) / 3) * 4
    encoded := make([]byte, out_len)
    t0 := time.Now()
    p := 0
    for i := 0; i < len_sz; i += 3 {
        val := (uint32(raw[i]) << 16) | (uint32(raw[i+1]) << 8) | uint32(raw[i+2])
        encoded[p] = b64[(val>>18)&63]
        encoded[p+1] = b64[(val>>12)&63]
        encoded[p+2] = b64[(val>>6)&63]
        encoded[p+3] = b64[val&63]
        p += 4
    }
    hash := uint64(0)
    for _, b := range encoded { hash = hash*31 + uint64(b) }
    ms := float64(time.Since(t0).Microseconds()) / 1000.0
    fmt.Printf("[RESULT] Compute: %.2f ms, Hash: %d\n", ms, hash)
}
