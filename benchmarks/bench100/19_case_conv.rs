
use std::time::Instant;
fn main() {
    let size = 10000000;
    let mut b: Vec<u8> = (0..size).map(|i| (97 + (i % 26)) as u8).collect();
    let t0 = Instant::now();
    for c in b.iter_mut() { if *c >= b'a' && *c <= b'z' { *c -= 32; } }
    let count = b.iter().filter(|&&c| c == b'A').count();
    println!("[RESULT] Compute: {:.2} ms, CountA: {}", t0.elapsed().as_secs_f64()*1000.0, count);
}
