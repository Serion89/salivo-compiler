
use std::time::Instant;
fn main() {
    let size = 10000000;
    let b: Vec<u8> = (0..size).map(|i| (i & 255) as u8).collect();
    let t0 = Instant::now();
    let mut crc: u32 = 0xFFFFFFFF;
    for &x in &b {
        crc ^= x as u32;
        for _ in 0..8 { crc = if (crc & 1) != 0 { (crc >> 1) ^ 0xEDB88320 } else { crc >> 1 }; }
    }
    crc = !crc;
    println!("[RESULT] Compute: {:.2} ms, CRC: {}", t0.elapsed().as_secs_f64()*1000.0, crc);
}
