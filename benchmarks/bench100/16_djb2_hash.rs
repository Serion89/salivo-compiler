
use std::time::Instant;
fn main() {
    let n: i64 = 500000;
    // Target >= 50 ms (~0.02 ms/rep)
    let reps: i64 = 3000;
    let t0 = Instant::now();
    let mut base: i64 = 0;
    let mut prev: i64 = 0;
    let mut bad = false;
    for rep in 0..reps {
        // Anti-fold: carry runtime (prev - base == 0) into seed outside hot loop
        let h0: i64 = 5381 + prev.wrapping_sub(base);
        let mut cur: i64 = 0;
        for i in 0..n {
            let mut h: i64 = h0.wrapping_add(i);
            for _ in 0..50 { h = h.wrapping_shl(5).wrapping_add(h).wrapping_add(65); }
            cur ^= h;
        }
        if rep == 0 { base = cur; } else if cur != base { bad = true; }
        prev = cur;
    }
    let total = if bad { -1 } else { base };
    let ns = t0.elapsed().as_nanos();
    println!("[RESULT] Compute: {:.2} ms, Hash: {}, ns: {}, reps: {}", (ns as f64) / (reps as f64) / 1e6, total, ns, reps);
}
