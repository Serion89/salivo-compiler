
use std::time::Instant;
fn tak(x: i64, y: i64, z: i64) -> i64 {
    if y < x { tak(tak(x - 1, y, z), tak(y - 1, z, x), tak(z - 1, x, y)) } else { z }
}
fn main() {
    let t0 = Instant::now();
    let mut sum: i64 = 0;
    for _ in 0..500 { sum += tak(18, 12, 6); }
    println!("[RESULT] Compute: {:.2} ms, Checksum: {}", t0.elapsed().as_secs_f64()*1000.0, sum);
}
