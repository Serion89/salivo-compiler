
use std::time::Instant;
fn main() {
    let n = 200000;
    let table_cap = 65536;
    let mut counts = vec![0i64; table_cap];
    let t0 = Instant::now();
    for i in 0..n {
        let mut h: u32 = 5381;
        let mut val = (i as u32).wrapping_mul(2654435761);
        for _ in 0..6 {
            h = h.wrapping_shl(5).wrapping_add(h).wrapping_add(val & 0xFF);
            val >>= 4;
        }
        counts[(h as usize) & (table_cap - 1)] += 1;
    }
    let non_zero = counts.iter().filter(|&&c| c > 0).count();
    let total: i64 = counts.iter().sum();
    println!("[RESULT] Compute: {:.2} ms, NonZero: {}, Total: {}", t0.elapsed().as_secs_f64()*1000.0, non_zero, total);
}
