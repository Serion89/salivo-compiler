
use std::time::Instant;
const CAP: usize = 256;
fn main() {
    let ops = 100000;
    let mut keys = [0i32; CAP];
    let mut vals = [0i32; CAP];
    let mut size = 0usize;
    let t0 = Instant::now();
    let (mut hits, mut misses) = (0i64, 0i64);
    for i in 0..ops {
        let key = ((i * 37 + (i / 10) * 13) % 500) as i32;
        let mut found = None;
        for k in 0..size {
            if keys[k] == key { found = Some(k); break; }
        }
        if let Some(idx) = found {
            hits += 1;
            let (k_val, v_val) = (keys[idx], vals[idx]);
            for k in (1..=idx).rev() { keys[k] = keys[k-1]; vals[k] = vals[k-1]; }
            keys[0] = k_val; vals[0] = v_val;
        } else {
            misses += 1;
            if size < CAP { size += 1; }
            for k in (1..size).rev() { keys[k] = keys[k-1]; vals[k] = vals[k-1]; }
            keys[0] = key; vals[0] = i as i32;
        }
    }
    println!("[RESULT] Compute: {:.2} ms, Hits: {}, Misses: {}", t0.elapsed().as_secs_f64()*1000.0, hits, misses);
}
