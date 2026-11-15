
use std::time::Instant;
fn main() {
    let steps = 500000; let dt = 0.01f64;
    let t0 = Instant::now();
    let (mut x, mut y, mut vx, mut vy) = (0.0f64, 1.0f64, 0.5f64, 0.0f64);
    for _ in 0..steps {
        let r2 = x*x + y*y + 0.1;
        let f = -1.0 / (r2 * r2);
        vx += f * x * dt; vy += f * y * dt;
        x += vx * dt; y += vy * dt;
    }
    println!("[RESULT] Compute: {:.2} ms, Pos: {:.6}", t0.elapsed().as_secs_f64()*1000.0, x);
}
