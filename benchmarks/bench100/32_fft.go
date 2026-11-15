
package main
import (
    "fmt"
    "math"
    "time"
)
const N = 16384
const PI = 3.14159265358979323846
func main() {
    rex := make([]float64, N)
    imx := make([]float64, N)
    for i := 0; i < N; i++ {
        rex[i] = math.Cos(float64(i) * 0.1)
        imx[i] = math.Sin(float64(i) * 0.1)
    }
    t0 := time.Now()
    j := 0
    for i := 0; i < N-1; i++ {
        if i < j {
            rex[i], rex[j] = rex[j], rex[i]
            imx[i], imx[j] = imx[j], imx[i]
        }
        k := N >> 1
        for k <= j { j -= k; k >>= 1 }
        j += k
    }
    for l := 2; l <= N; l <<= 1 {
        ang := -2.0 * PI / float64(l)
        wlen_r, wlen_i := math.Cos(ang), math.Sin(ang)
        for i := 0; i < N; i += l {
            w_r, w_i := 1.0, 0.0
            for k := 0; k < l/2; k++ {
                u_r, u_i := rex[i+k], imx[i+k]
                v_r := rex[i+k+l/2]*w_r - imx[i+k+l/2]*w_i
                v_i := rex[i+k+l/2]*w_i + imx[i+k+l/2]*w_r
                rex[i+k] = u_r + v_r
                imx[i+k] = u_i + v_i
                rex[i+k+l/2] = u_r - v_r
                imx[i+k+l/2] = u_i - v_i
                nw_r := w_r*wlen_r - w_i*wlen_i
                w_i = w_r*wlen_i + w_i*wlen_r
                w_r = nw_r
            }
        }
    }
    norm := 0.0
    for i := 0; i < N; i++ { norm += rex[i]*rex[i] + imx[i]*imx[i] }
    ms := float64(time.Since(t0).Microseconds()) / 1000.0
    fmt.Printf("[RESULT] Compute: %.2f ms, Norm: %.2f\n", ms, norm)
}
