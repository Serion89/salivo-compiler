
package main
import (
    "fmt"
    "time"
)
const PAIRS = 1000
const LEN = 32
func main() {
    s1 := make([]byte, LEN)
    s2 := make([]byte, LEN)
    var dp [LEN + 1][LEN + 1]int32
    t0 := time.Now()
    totalDist := int64(0)
    for p := 0; p < PAIRS; p++ {
        for i := 0; i < LEN; i++ {
            s1[i] = byte('A' + ((p*7 + i*13) % 26))
            s2[i] = byte('A' + ((p*11 + i*17) % 26))
        }
        for i := 0; i <= LEN; i++ { dp[i][0] = int32(i) }
        for j := 0; j <= LEN; j++ { dp[0][j] = int32(j) }
        for i := 1; i <= LEN; i++ {
            for j := 1; j <= LEN; j++ {
                cost := int32(1)
                if s1[i-1] == s2[j-1] { cost = 0 }
                del := dp[i-1][j] + 1
                ins := dp[i][j-1] + 1
                sub := dp[i-1][j-1] + cost
                min_v := del
                if ins < min_v { min_v = ins }
                if sub < min_v { min_v = sub }
                dp[i][j] = min_v
            }
        }
        totalDist += int64(dp[LEN][LEN])
    }
    ms := float64(time.Since(t0).Microseconds()) / 1000.0
    fmt.Printf("[RESULT] Compute: %.2f ms, TotalDist: %d\n", ms, totalDist)
}
