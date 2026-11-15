
use std::time::Instant;
fn main() {
    let count = 6250000;
    let b: Vec<i64> = (0..count).map(|i| (i & 255) as i64).collect();
    let t0 = Instant::now();
    let sum: i64 = b.iter().sum();
    println!("[RESULT] Compute: {:.2} ms, Sum: {}", t0.elapsed().as_secs_f64()*1000.0, sum);
}
