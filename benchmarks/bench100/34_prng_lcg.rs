
use std::time::Instant;
fn main() {
    let n: i64 = 50000000;
    let mut state: u64 = 0x853c49e6748fea9b;
    let t0 = Instant::now();
    let mut xor_sum: u64 = 0;
    for _ in 0..n {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        xor_sum ^= state;
    }
    println!("[RESULT] Compute: {:.2} ms, Xor: {}", t0.elapsed().as_secs_f64()*1000.0, xor_sum);
}
