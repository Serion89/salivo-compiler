package main
import ("fmt";"time")
func main() {
    w, h := 1024, 1024
    size := w * h
    src := make([]byte, size)
    dst := make([]byte, size)
    for i := range src { src[i] = byte(i % 256) }
    t0 := time.Now()
    for y := 1; y < h-1; y++ {
        rowOff := y * w
        for x := 1; x < w-1; x++ {
            sum := 0
            for dy := -1; dy <= 1; dy++ {
                nyOff := (y + dy) * w
                for dx := -1; dx <= 1; dx++ {
                    sum += int(src[nyOff+x+dx])
                }
            }
            dst[rowOff+x] = byte(sum / 9)
        }
    }
    check := 0
    for j := 0; j < size; j += 1024 { check += int(dst[j]) }
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Checksum: %d\n", e, check)
}
