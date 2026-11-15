package main
import ("fmt";"time")
func main() {
    limit := 10000000
    t0 := time.Now()
    isPrime := make([]byte, limit+1)
    for i := range isPrime { isPrime[i] = 1 }
    isPrime[0], isPrime[1] = 0, 0
    for p := 2; p*p <= limit; p++ {
        if isPrime[p] == 1 {
            for m := p * p; m <= limit; m += p { isPrime[m] = 0 }
        }
    }
    count := 0
    for _, v := range isPrime { if v == 1 { count++ } }
    e := float64(time.Since(t0).Nanoseconds()) / 1e6
    fmt.Printf("[RESULT] Compute: %.2f ms, Primes: %d\n", e, count)
}
