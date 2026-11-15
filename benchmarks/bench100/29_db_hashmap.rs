use std::time::Instant;
use std::collections::HashMap;
fn main() {
    let n = 500000;
    let t0 = Instant::now();
    let mut map = HashMap::with_capacity(n);
    for i in 0..n { map.insert(format!("key_{}", i), i as i64 * 7); }
    let mut sum: i64 = 0;
    for i in 0..n { if let Some(&v) = map.get(&format!("key_{}", i)) { sum += v; } }
    let e = t0.elapsed().as_secs_f64()*1000.0;
    println!("[RESULT] Compute: {:.2} ms, Entries: {}, Checksum: {}", e, map.len(), sum);
}
