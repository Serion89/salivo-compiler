package main

import (
	"fmt"
	"time"
)

func runMatmul(n int) float64 {
	count := n * n
	a := make([]float64, count)
	b := make([]float64, count)
	c := make([]float64, count)

	for i := 0; i < n; i++ {
		for j := 0; j < n; j++ {
			offset := i*n + j
			a[offset] = float64((i+j)%100) * 0.01
			b[offset] = float64((i*j)%100) * 0.01
			c[offset] = 0.0
		}
	}

	t0 := time.Now()

	for i := 0; i < n; i++ {
		for j := 0; j < n; j++ {
			sum := 0.0
			for k := 0; k < n; k++ {
				sum += a[i*n+k] * b[k*n+j]
			}
			c[i*n+j] = sum
		}
	}

	dur := time.Since(t0)
	ms := float64(dur.Nanoseconds()) / 1e6

	checksum := c[0] + c[(n-1)*n+(n-1)]
	fmt.Printf("RESULT: chk=%.6f compute_ms=%.2f\n", checksum, ms)
	return checksum
}

func main() {
	runMatmul(400)
}
