package main

import "fmt"

//go:noinline
func runMatmul(n int64) float64 {
	a := make([]float64, n*n)
	b := make([]float64, n*n)
	c := make([]float64, n*n)

	for i := int64(0); i < n; i++ {
		for j := int64(0); j < n; j++ {
			offset := i*n + j
			a[offset] = float64((i+j)%100) * 0.01
			b[offset] = float64((i*j)%100) * 0.01
			c[offset] = 0.0
		}
	}

	for i := int64(0); i < n; i++ {
		for j := int64(0); j < n; j++ {
			sum := 0.0
			for k := int64(0); k < n; k++ {
				sum += a[i*n+k] * b[k*n+j]
			}
			c[i*n+j] = sum
		}
	}

	checksum := c[0] + c[(n-1)*n+(n-1)]
	return checksum
}

func main() {
	n := int64(300)
	chk := runMatmul(n)
	fmt.Printf("Matmul Complete: checksum=%d\n", int64(chk*1000.0))
}
