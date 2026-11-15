use std::time::Instant;
fn main() {
    let n = 500000;
    let t0 = Instant::now();
    let mut total: i64 = 0;
    for i in 0..n {
        let mut v = vec![0u8; 256];
        v[0] = (i & 0xFF) as u8; v[255] = ((i >> 8) & 0xFF) as u8;
        total += v[0] as i64 + v[255] as i64;
    }
    let e = t0.elapsed().as_secs_f64()*1000.0;
    println!("[RESULT] Compute: {:.2} ms, Checksum: {}", e, total);
}
