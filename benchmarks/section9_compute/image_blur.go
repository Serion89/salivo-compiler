package main

import "fmt"

func runImageBlur(w, h int) int64 {
	count := w * h
	src := make([]int64, count)
	dst := make([]int64, count)

	for y := 0; y < h; y++ {
		for x := 0; x < w; x++ {
			src[y*w+x] = int64((y*33 + x*19) % 256)
		}
	}

	for y := 1; y < h-1; y++ {
		for x := 1; x < w-1; x++ {
			sum := int64(0)
			for dy := -1; dy <= 1; dy++ {
				for dx := -1; dx <= 1; dx++ {
					sum += src[(y+dy)*w+(x+dx)]
				}
			}
			dst[y*w+x] = sum / 9
		}
	}

	checksum := int64(0)
	for y := 1; y < h-1; y++ {
		for x := 1; x < w-1; x++ {
			checksum += dst[y*w+x]
		}
	}

	return checksum
}

func main() {
	w := 1024
	h := 1024
	chk := runImageBlur(w, h)
	fmt.Printf("Image Blur Complete: checksum=%d\n", chk)
}
