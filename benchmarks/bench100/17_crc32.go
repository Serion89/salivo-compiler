package main
import (
    "fmt"
    "time"
)
func main() {
    size := 10000000
    buf := make([]byte, size)
    for i := range buf { buf[i] = byte(i & 255) }
    t0 := time.Now()
    var crc uint32 = 0xFFFFFFFF
    for _, b := range buf {
        crc ^= uint32(b)
        for k := 0; k < 8; k++ {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB88320
            } else {
                crc >>= 1
            }
        }
    }
    crc = ^crc
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, CRC: %d\n", e, crc)
}
