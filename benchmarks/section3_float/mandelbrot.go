package main

import "fmt"

//go:noinline
func computeMandelbrot(width, height, maxIter int64) int64 {
	totalEscaped := int64(0)
	for y := int64(0); y < height; y++ {
		ci := (float64(y)*2.0)/float64(height) - 1.0
		for x := int64(0); x < width; x++ {
			cr := (float64(x)*3.0)/float64(width) - 2.0
			zr := 0.0
			zi := 0.0
			iter := int64(0)
			escaped := false
			for iter < maxIter && !escaped {
				zr2 := zr * zr
				zi2 := zi * zi
				if zr2+zi2 > 4.0 {
					escaped = true
				} else {
					zi = 2.0*zr*zi + ci
					zr = zr2 - zi2 + cr
					iter++
				}
			}
			if escaped {
				totalEscaped++
			}
		}
	}
	return totalEscaped
}

func main() {
	w := int64(1500)
	h := int64(1500)
	maxIter := int64(500)
	escaped := computeMandelbrot(w, h, maxIter)
	fmt.Printf("Mandelbrot Complete: escaped=%d\n", escaped)
}
