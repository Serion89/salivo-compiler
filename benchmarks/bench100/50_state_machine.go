
package main
import (
    "fmt"
    "time"
)
func main() {
    n := int64(10000000)
    state := 0
    var transitions [8]int64
    t0 := time.Now()
    for i := int64(0); i < n; i++ {
        event := (i ^ (i >> 3)) & 3
        transitions[state]++
        switch state {
        case 0:
            if event == 0 { state = 1 } else { state = 2 }
        case 1:
            if event == 1 { state = 3 } else { state = 0 }
        case 2:
            if event == 2 { state = 4 } else { state = 1 }
        case 3:
            if event == 3 { state = 5 } else { state = 2 }
        case 4:
            if event == 0 { state = 6 } else { state = 3 }
        case 5:
            if event == 1 { state = 7 } else { state = 4 }
        case 6:
            if event == 2 { state = 0 } else { state = 5 }
        case 7:
            if event == 3 { state = 2 } else { state = 6 }
        }
    }
    checksum := int64(0)
    for _, t := range transitions { checksum = checksum*37 + t }
    ms := float64(time.Since(t0).Microseconds()) / 1000.0
    fmt.Printf("[RESULT] Compute: %.2f ms, State: %d, Checksum: %d\n", ms, state, checksum)
}
