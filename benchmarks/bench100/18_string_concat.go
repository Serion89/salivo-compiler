package main
import (
    "bytes"
    "fmt"
    "strconv"
    "time"
)
func main() {
    n := 100000
    t0 := time.Now()
    var buf bytes.Buffer
    for i := 0; i < n; i++ {
        buf.WriteString(strconv.Itoa(i))
        buf.WriteByte(',')
    }
    b := buf.Bytes()
    commas := 0
    for _, c := range b { if c == ',' { commas++ } }
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Commas: %d\n", e, commas)
}
