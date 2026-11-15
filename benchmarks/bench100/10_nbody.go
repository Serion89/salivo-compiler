package main
import ("fmt";"time")
func main() {
    steps := 500000
    dt := 0.01
    t0 := time.Now()
    x, y, vx, vy := 0.0, 1.0, 0.5, 0.0
    for i := 0; i < steps; i++ {
        r2 := x*x + y*y + 0.1
        r := r2
        f := -1.0 / (r * r2)
        vx += f * x * dt
        vy += f * y * dt
        x += vx * dt
        y += vy * dt
    }
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Pos: %.6f\n", e, x)
}
