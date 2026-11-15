use std::time::Instant;

#[inline(never)]
fn run_matmul(n: usize) -> f64 {
    let mut a = vec![0.0f64; n * n];
    let mut b = vec![0.0f64; n * n];
    let mut c = vec![0.0f64; n * n];

    for i in 0..n {
        for j in 0..n {
            let offset = i * n + j;
            a[offset] = ((i + j) % 100) as f64 * 0.01;
            b[offset] = ((i * j) % 100) as f64 * 0.01;
            c[offset] = 0.0;
        }
    }

    let t0 = Instant::now();

    for i in 0..n {
        for j in 0..n {
            let mut sum = 0.0f64;
            for k in 0..n {
                sum += a[i * n + k] * b[k * n + j];
            }
            c[i * n + j] = sum;
        }
    }

    let dur = t0.elapsed();
    let ms = dur.as_secs_f64() * 1000.0;

    let checksum = c[0] + c[(n - 1) * n + (n - 1)];
    println!("RESULT: chk={:.6} compute_ms={:.2}", checksum, ms);
    checksum
}

fn main() {
    run_matmul(400);
}
