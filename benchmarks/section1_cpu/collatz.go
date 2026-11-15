package main

import "fmt"

//go:noinline
func collatzLen(n int64) int64 {
	steps := int64(0)
	val := n
	for val > 1 {
		if val%2 == 0 {
			val /= 2
		} else {
			val = 3*val + 1
		}
		steps++
	}
	return steps
}

//go:noinline
func runCollatz(limit int64) int64 {
	maxSteps := int64(0)
	totalSteps := int64(0)
	for i := int64(1); i <= limit; i++ {
		s := collatzLen(i)
		if s > maxSteps {
			maxSteps = s
		}
		totalSteps += s
	}
	return totalSteps
}

func main() {
	limit := int64(3000000)
	res := runCollatz(limit)
	fmt.Printf("Collatz Complete: total=%d\n", res)
}
