package main
import ("fmt";"time")
func main() {
    size := 1000000
    src := make([]byte, size)
    dst := make([]byte, size*2)
    for i := range src { src[i] = byte((i / 10) & 255) }
    t0 := time.Now()
    srcI, dstI := 0, 0
    for srcI < size {
        b := src[srcI]
        run := 1
        for srcI+run < size && src[srcI+run] == b && run < 255 {
            run++
        }
        dst[dstI] = byte(run)
        dst[dstI+1] = b
        dstI += 2
        srcI += run
    }
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, OutBytes: %d\n", e, dstI)
}
