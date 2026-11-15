
use std::time::Instant;
fn main() {
    let n = 2000000;
    let mut v = Vec::with_capacity(16);
    let t0 = Instant::now();
    for i in 0..n { v.push(i as i64 * 5); }
    let sum: i64 = (0..1000).map(|j| v[j * 2000]).sum();
    println!("[RESULT] Compute: {:.2} ms, Len: {}, Sum: {}", t0.elapsed().as_secs_f64()*1000.0, v.len(), sum);
}
