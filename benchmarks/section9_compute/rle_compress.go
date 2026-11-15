package main

import "fmt"

func runRleBench(count int) int64 {
	raw := make([]int64, count)
	comp := make([]int64, count*2)
	decomp := make([]int64, count)

	i := 0
	val := int64(65)
	for i < count {
		runLen := (i*7+13)%40 + 1
		for k := 0; k < runLen && (i+k) < count; k++ {
			raw[i+k] = val
		}
		val = (val + 1) % 256
		i += runLen
	}

	inPos := 0
	outPos := 0
	for inPos < count {
		cur := raw[inPos]
		run := 1
		for (inPos+run) < count && raw[inPos+run] == cur && run < 255 {
			run++
		}
		comp[outPos] = int64(run)
		comp[outPos+1] = cur
		outPos += 2
		inPos += run
	}

	dIn := 0
	dOut := 0
	for dIn < outPos {
		rLen := int(comp[dIn])
		bVal := comp[dIn+1]
		for j := 0; j < rLen; j++ {
			decomp[dOut+j] = bVal
		}
		dOut += rLen
		dIn += 2
	}

	checksum := int64(0)
	for v := 0; v < count; v++ {
		if raw[v] == decomp[v] {
			checksum += (decomp[v] % 100)
		}
	}

	return checksum
}

func main() {
	count := 500000
	chk := runRleBench(count)
	fmt.Printf("RLE Compress Complete: checksum=%d\n", chk)
}
