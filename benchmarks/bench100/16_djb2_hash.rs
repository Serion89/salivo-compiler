
use std::time::Instant;
fn main() {
    let n: i64 = 500000; let mut total: i64 = 0;
    let t0 = Instant::now();
    for i in 0..n {
        let mut h: i64 = 5381 + i;
        for _ in 0..50 { h = h.wrapping_shl(5).wrapping_add(h).wrapping_add(65); }
        total ^= h;
    }
    println!("[RESULT] Compute: {:.2} ms, Hash: {}", t0.elapsed().as_secs_f64()*1000.0, total);
}
