use std::time::Instant;
fn main() {
    let n = 5000000;
    let t0 = Instant::now();
    let mut sum: f64 = 0.0;
    for i in 1..=n { let x = i as f64; sum += x*x + x/3.14159 + 1.0/(x+1.0); }
    let e = t0.elapsed().as_secs_f64()*1000.0;
    println!("[RESULT] Compute: {:.2} ms, Checksum: {:.6}", e, sum);
}
