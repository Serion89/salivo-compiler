package main

import "fmt"

//go:noinline
func countPrimesSieve(n int64) int64 {
	flags := make([]int64, n)
	for i := int64(0); i < n; i++ {
		flags[i] = 1
	}
	flags[0] = 0
	flags[1] = 0

	for p := int64(2); p*p < n; p++ {
		if flags[p] == 1 {
			for mult := p * p; mult < n; mult += p {
				flags[mult] = 0
			}
		}
	}

	count := int64(0)
	for j := int64(2); j < n; j++ {
		if flags[j] == 1 {
			count++
		}
	}
	return count
}

func main() {
	limit := int64(10000000)
	total := countPrimesSieve(limit)
	fmt.Printf("Prime Sieve Complete: count=%d\n", total)
}
