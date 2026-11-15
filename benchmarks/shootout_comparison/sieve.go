package main

import (
	"fmt"
	"time"
)

func countPrimes(limit int) int {
	flags := make([]byte, limit)
	for i := range flags {
		flags[i] = 1
	}
	flags[0] = 0
	flags[1] = 0

	for p := 2; p*p < limit; p++ {
		if flags[p] == 1 {
			for mult := p * p; mult < limit; mult += p {
				flags[mult] = 0
			}
		}
	}

	count := 0
	for j := 2; j < limit; j++ {
		if flags[j] == 1 {
			count++
		}
	}
	return count
}

func main() {
	limit := 20000000
	t0 := time.Now()
	total := countPrimes(limit)
	dur := time.Since(t0)
	ms := float64(dur.Nanoseconds()) / 1e6
	fmt.Printf("RESULT: count=%d compute_ms=%.2f\n", total, ms)
}
