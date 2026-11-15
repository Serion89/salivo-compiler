
use std::time::Instant;
fn main() {
    let n: i64 = 10000000;
    let mut seed: u64 = 123456789;
    let t0 = Instant::now();
    let mut in_circle: i64 = 0;
    for _ in 0..n {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let x = (seed & 0xFFFF) as f64 / 65535.0;
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let y = (seed & 0xFFFF) as f64 / 65535.0;
        if x*x + y*y <= 1.0 { in_circle += 1; }
    }
    let pi = 4.0 * (in_circle as f64) / (n as f64);
    println!("[RESULT] Compute: {:.2} ms, Pi: {:.6}, InCircle: {}", t0.elapsed().as_secs_f64()*1000.0, pi, in_circle);
}
