
use std::time::Instant;
fn main() {
    let n: i64 = 10000000;
    let mut sum = 0.0f64;
    let mut c = 0.0f64;
    let t0 = Instant::now();
    for i in 1..=n {
        let mut x = 1.0 / ((i & 1023) as f64);
        if (i & 1023) == 0 { x = 0.001; }
        let y = x - c;
        let t = sum + y;
        c = (t - sum) - y;
        sum = t;
    }
    println!("[RESULT] Compute: {:.2} ms, Sum: {:.6}", t0.elapsed().as_secs_f64()*1000.0, sum);
}
