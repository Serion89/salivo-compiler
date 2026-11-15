
use std::time::Instant;
fn main() {
    let n = 1000000;
    let mut vx = vec![0.0f64; n];
    let mut vy = vec![0.0f64; n];
    let mut vz = vec![0.0f64; n];
    for i in 0..n {
        vx[i] = ((i & 127) as f64) + 1.0;
        vy[i] = (((i * 3) & 127) as f64) + 1.0;
        vz[i] = (((i * 7) & 127) as f64) + 1.0;
    }
    let t0 = Instant::now();
    let mut sum_len = 0.0f64;
    for i in 0..n {
        let d2 = vx[i]*vx[i] + vy[i]*vy[i] + vz[i]*vz[i];
        let inv_len = 1.0 / d2.sqrt();
        vx[i] *= inv_len; vy[i] *= inv_len; vz[i] *= inv_len;
        sum_len += vx[i] + vy[i] + vz[i];
    }
    println!("[RESULT] Compute: {:.2} ms, Sum: {:.2}", t0.elapsed().as_secs_f64()*1000.0, sum_len);
}
