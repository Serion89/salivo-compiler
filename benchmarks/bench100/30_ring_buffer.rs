
use std::time::Instant;
fn main() {
    let cap = 65536; let mask = cap - 1;
    let mut ring = vec![0i64; cap];
    let n = 1000000;
    let t0 = Instant::now();
    let (mut head, mut tail, mut sum) = (0usize, 0usize, 0i64);
    for i in 0..n {
        ring[head & mask] = i as i64; head += 1;
        if head - tail >= 16 { sum += ring[tail & mask]; tail += 1; }
    }
    while tail < head { sum += ring[tail & mask]; tail += 1; }
    println!("[RESULT] Compute: {:.2} ms, Checksum: {}", t0.elapsed().as_secs_f64()*1000.0, sum);
}
