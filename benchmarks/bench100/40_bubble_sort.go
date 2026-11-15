
package main
import (
    "fmt"
    "time"
)
const ARRAYS = 2000
const LEN = 200
func main() {
    arr := make([]int32, LEN)
    t0 := time.Now()
    checksum := int64(0)
    for a := 0; a < ARRAYS; a++ {
        for i := 0; i < LEN; i++ { arr[i] = int32((a*1000 + i*37 + 13) % 9973) }
        for i := 0; i < LEN-1; i++ {
            swapped := false
            for j := 0; j < LEN-i-1; j++ {
                if arr[j] > arr[j+1] {
                    arr[j], arr[j+1] = arr[j+1], arr[j]
                    swapped = true
                }
            }
            if !swapped { break }
        }
        checksum += int64(arr[0] + arr[LEN-1])
    }
    ms := float64(time.Since(t0).Microseconds()) / 1000.0
    fmt.Printf("[RESULT] Compute: %.2f ms, Checksum: %d\n", ms, checksum)
}
