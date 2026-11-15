
use std::time::Instant;
fn main() {
    let n = 1000000;
    let a: Vec<i64> = (0..n).map(|i| i as i64 * 3).collect();
    let queries = 5000000;
    let t0 = Instant::now();
    let mut found = 0;
    for q in 0..queries {
        let target = (q as i64 * 7) % (n as i64 * 3);
        let mut low = 0; let mut high = n - 1;
        while low <= high {
            let mid = (low + high) / 2;
            let val = a[mid];
            if val == target { found += 1; break; }
            if val < target { low = mid + 1; } else { high = mid - 1; }
        }
    }
    println!("[RESULT] Compute: {:.2} ms, Found: {}", t0.elapsed().as_secs_f64()*1000.0, found);
}
