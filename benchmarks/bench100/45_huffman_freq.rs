
use std::time::Instant;
fn main() {
    let len = 10000000;
    let mut buf = vec![0u8; len];
    for i in 0..len { buf[i] = ((i * 37 + i / 100) & 255) as u8; }
    let mut freq = [0i64; 256];
    let t0 = Instant::now();
    for &b in &buf { freq[b as usize] += 1; }
    let mut checksum: i64 = 0;
    for &f in &freq { checksum = checksum.wrapping_mul(33).wrapping_add(f); }
    println!("[RESULT] Compute: {:.2} ms, Checksum: {}", t0.elapsed().as_secs_f64()*1000.0, checksum);
}
