package main
import (
    "encoding/json"
    "fmt"
    "time"
)
type Record struct {
    ID     int64  `json:"id"`
    Name   string `json:"name"`
    Status string `json:"status"`
    Score  int64  `json:"score"`
}
func main() {
    n := 10000
    doc := []byte(`{"id":42,"name":"salivo_record","status":"active","score":999}`)
    t0 := time.Now()
    var sum int64
    for i := 0; i < n; i++ {
        var rec Record
        _ = json.Unmarshal(doc, &rec)
        sum += rec.ID
    }
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Checksum: %d\n", e, sum)
}
