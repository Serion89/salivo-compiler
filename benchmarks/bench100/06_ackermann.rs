
use std::time::Instant;
fn ack(m: i64, n: i64) -> i64 {
    if m == 0 { n + 1 } else if n == 0 { ack(m - 1, 1) } else { ack(m - 1, ack(m, n - 1)) }
}
fn main() {
    let t0 = Instant::now();
    let r = ack(3, 11);
    println!("[RESULT] Compute: {:.2} ms, Ack: {}", t0.elapsed().as_secs_f64()*1000.0, r);
}
