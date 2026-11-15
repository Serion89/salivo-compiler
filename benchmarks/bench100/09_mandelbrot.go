package main
import ("fmt";"time")
func main() {
    w, h, maxIter := 1500, 1500, 500
    t0 := time.Now()
    inCount := 0
    for y := 0; y < h; y++ {
        ci := (float64(y)*2.0/float64(h)) - 1.0
        for x := 0; x < w; x++ {
            cr := (float64(x)*3.0/float64(w)) - 2.0
            zr, zi := 0.0, 0.0
            iter := 0
            for iter < maxIter {
                zr2, zi2 := zr*zr, zi*zi
                if zr2+zi2 > 4.0 { break }
                zi = 2.0*zr*zi + ci
                zr = zr2 - zi2 + cr
                iter++
            }
            if iter == maxIter { inCount++ }
        }
    }
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, InSet: %d\n", e, inCount)
}
