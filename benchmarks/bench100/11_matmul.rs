use std::time::Instant;
fn main() {
    let n = 512usize;
    let mut a = vec![0.0f64; n*n];
    let mut b = vec![0.0f64; n*n];
    let mut c = vec![0.0f64; n*n];
    for i in 0..n*n { a[i] = (i % 100) as f64 * 0.01; b[i] = ((i+37) % 100) as f64 * 0.01; }
    let t0 = Instant::now();
    for i in 0..n { for k in 0..n { let av = a[i*n+k]; for j in 0..n { c[i*n+j] += av * b[k*n+j]; } } }
    let checksum: f64 = c.iter().sum();
    let e = t0.elapsed().as_secs_f64()*1000.0;
    println!("[RESULT] Compute: {:.2} ms, Checksum: {:.4}", e, checksum);
}
