
use std::time::Instant;
fn main() {
    let len = 20000000;
    let mut buf = vec![0u8; len];
    for i in 0..len { buf[i] = (i & 255) as u8; }
    let key: [u8; 8] = [0x5A, 0xA5, 0x3C, 0xC3, 0x0F, 0xF0, 0x69, 0x96];
    let t0 = Instant::now();
    for i in 0..len { buf[i] ^= key[i & 7]; }
    for i in 0..len { buf[i] ^= key[i & 7]; }
    let sum: u64 = buf.iter().map(|&x| x as u64).sum();
    println!("[RESULT] Compute: {:.2} ms, Sum: {}", t0.elapsed().as_secs_f64()*1000.0, sum);
}
