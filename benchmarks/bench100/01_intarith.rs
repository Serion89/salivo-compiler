
use std::time::Instant;
fn main() {
    let n: i64 = 10000000;
    let t0 = Instant::now();
    let mut sum: i64 = 0;
    for i in 0..n { sum = sum.wrapping_add(i*i + i*7 - i/3); }
    println!("[RESULT] Compute: {:.2} ms, Checksum: {}", t0.elapsed().as_secs_f64()*1000.0, sum);
}
