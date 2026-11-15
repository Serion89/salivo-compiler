
use std::time::Instant;
fn main() {
    let n = 10000000;
    let mut a = vec![0.0f64; n];
    let mut b = vec![0.0f64; n];
    for i in 0..n {
        a[i] = ((i & 127) as f64) * 0.125;
        b[i] = (((i + 3) & 127) as f64) * 0.0625;
    }
    let t0 = Instant::now();
    let dot: f64 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    println!("[RESULT] Compute: {:.2} ms, Dot: {:.2}", t0.elapsed().as_secs_f64()*1000.0, dot);
}
