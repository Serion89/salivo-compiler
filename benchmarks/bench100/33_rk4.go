
package main
import (
    "fmt"
    "time"
)
func main() {
    steps := 1000000
    dt := 0.001
    x, v := 1.0, 0.0
    omega2, gamma_d := 4.0, 0.01
    t0 := time.Now()
    sum_x := 0.0
    for i := 0; i < steps; i++ {
        k1_x := v
        k1_v := -omega2*x - gamma_d*v
        x_half := x + 0.5*dt*k1_x
        v_half := v + 0.5*dt*k1_v
        k2_x := v_half
        k2_v := -omega2*x_half - gamma_d*v_half
        x_half2 := x + 0.5*dt*k2_x
        v_half2 := v + 0.5*dt*k2_v
        k3_x := v_half2
        k3_v := -omega2*x_half2 - gamma_d*v_half2
        x_full := x + dt*k3_x
        v_full := v + dt*k3_v
        k4_x := v_full
        k4_v := -omega2*x_full - gamma_d*v_full
        x += (dt / 6.0) * (k1_x + 2.0*k2_x + 2.0*k3_x + k4_x)
        v += (dt / 6.0) * (k1_v + 2.0*k2_v + 2.0*k3_v + k4_v)
        sum_x += x
    }
    ms := float64(time.Since(t0).Microseconds()) / 1000.0
    fmt.Printf("[RESULT] Compute: %.2f ms, X: %.4f, SumX: %.2f\n", ms, x, sum_x)
}
