package main
import ("fmt";"time")
func main() {
    limit := int64(3000000); maxSteps, maxNum := 0, int64(0)
    t0 := time.Now()
    for i := int64(1); i <= limit; i++ {
        n, steps := i, 0
        for n != 1 {
            if (n & 1) == 0 { n /= 2 } else { n = 3*n + 1 }
            steps++
        }
        if steps > maxSteps { maxSteps, maxNum = steps, i }
    }
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Num: %d, Steps: %d\n", e, maxNum, maxSteps)
}
