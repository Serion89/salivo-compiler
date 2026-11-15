package main
import ("fmt";"time")
func tak(x, y, z int) int {
    if y < x { return tak(tak(x-1, y, z), tak(y-1, z, x), tak(z-1, x, y)) }
    return z
}
func main() {
    t0 := time.Now()
    sum := 0
    for i := 0; i < 500; i++ { sum += tak(18, 12, 6) }
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Checksum: %d\n", e, sum)
}
