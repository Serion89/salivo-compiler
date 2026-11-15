
use std::time::Instant;
fn main() {
    let n: i64 = 20000000;
    let mut x: i64 = 123456789;
    let t0 = Instant::now();
    for i in 0..n { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x = x.wrapping_add(i); }
    println!("[RESULT] Compute: {:.2} ms, State: {}", t0.elapsed().as_secs_f64()*1000.0, x);
}
