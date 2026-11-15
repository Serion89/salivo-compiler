package main
import (
    "crypto/sha256"
    "encoding/hex"
    "fmt"
    "time"
)
func main() {
    n := 10000
    t0 := time.Now()
    h := "init_string_block_data_for_sha256"
    for i := 0; i < n; i++ {
        b := sha256.Sum256([]byte(h))
        h = hex.EncodeToString(b[:])
    }
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Hash: %s\n", e, h[:8])
}
