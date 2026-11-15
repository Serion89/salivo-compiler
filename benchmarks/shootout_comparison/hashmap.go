package main

import (
	"fmt"
	"time"
)

func main() {
	count := int64(1000000)
	t0 := time.Now()

	m := make(map[int64]int64, count)
	for i := int64(0); i < count; i++ {
		m[i] = i*2 + 1
	}

	sum := int64(0)
	for q := int64(0); q < count; q++ {
		sum += m[q]
	}

	dur := time.Since(t0)
	ms := float64(dur.Nanoseconds()) / 1e6
	fmt.Printf("RESULT: sum=%d compute_ms=%.2f\n", sum, ms)
}
