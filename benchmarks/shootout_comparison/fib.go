package main

import (
	"fmt"
	"time"
)

func fib(n int64) int64 {
	if n <= 1 {
		return n
	}
	return fib(n-1) + fib(n-2)
}

func main() {
	t0 := time.Now()
	res := fib(38)
	dur := time.Since(t0)
	ms := float64(dur.Nanoseconds()) / 1e6
	fmt.Printf("RESULT: val=%d compute_ms=%.2f\n", res, ms)
}
