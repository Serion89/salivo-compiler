
use std::time::Instant;
const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
fn main() {
    let len = 2000000;
    let mut raw = vec![0u8; len];
    for i in 0..len { raw[i] = ((i * 37 + 13) & 255) as u8; }
    let out_len = ((len + 2) / 3) * 4;
    let mut encoded = vec![0u8; out_len];
    let t0 = Instant::now();
    let mut p = 0;
    let mut i = 0;
    while i < len {
        let val = ((raw[i] as u32) << 16) | ((raw[i+1] as u32) << 8) | (raw[i+2] as u32);
        encoded[p] = B64[((val >> 18) & 63) as usize];
        encoded[p+1] = B64[((val >> 12) & 63) as usize];
        encoded[p+2] = B64[((val >> 6) & 63) as usize];
        encoded[p+3] = B64[(val & 63) as usize];
        p += 4;
        i += 3;
    }
    let mut hash: u64 = 0;
    for &b in &encoded { hash = hash.wrapping_mul(31).wrapping_add(b as u64); }
    println!("[RESULT] Compute: {:.2} ms, Hash: {}", t0.elapsed().as_secs_f64()*1000.0, hash);
}
