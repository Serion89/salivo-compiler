
use std::time::Instant;
fn main() {
    let steps = 1000000;
    let dt = 0.001f64;
    let (mut x, mut v) = (1.0f64, 0.0f64);
    let (omega2, gamma_d) = (4.0f64, 0.01f64);
    let t0 = Instant::now();
    let mut sum_x = 0.0f64;
    for _ in 0..steps {
        let k1_x = v;
        let k1_v = -omega2 * x - gamma_d * v;
        let x_half = x + 0.5 * dt * k1_x;
        let v_half = v + 0.5 * dt * k1_v;
        let k2_x = v_half;
        let k2_v = -omega2 * x_half - gamma_d * v_half;
        let x_half2 = x + 0.5 * dt * k2_x;
        let v_half2 = v + 0.5 * dt * k2_v;
        let k3_x = v_half2;
        let k3_v = -omega2 * x_half2 - gamma_d * v_half2;
        let x_full = x + dt * k3_x;
        let v_full = v + dt * k3_v;
        let k4_x = v_full;
        let k4_v = -omega2 * x_full - gamma_d * v_full;
        x += (dt / 6.0) * (k1_x + 2.0*k2_x + 2.0*k3_x + k4_x);
        v += (dt / 6.0) * (k1_v + 2.0*k2_v + 2.0*k3_v + k4_v);
        sum_x += x;
    }
    println!("[RESULT] Compute: {:.2} ms, X: {:.4}, SumX: {:.2}", t0.elapsed().as_secs_f64()*1000.0, x, sum_x);
}
