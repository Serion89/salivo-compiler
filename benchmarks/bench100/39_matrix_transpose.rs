
use std::time::Instant;
const DIM: usize = 512;
fn main() {
    let mut m = vec![0i64; DIM * DIM];
    for i in 0..DIM {
        for j in 0..DIM { m[i * DIM + j] = (i * DIM + j) as i64; }
    }
    let t0 = Instant::now();
    for _ in 0..10 {
        for i in 0..DIM {
            for j in i+1..DIM {
                let idx1 = i * DIM + j;
                let idx2 = j * DIM + i;
                m.swap(idx1, idx2);
            }
        }
    }
    let trace: i64 = (0..DIM).map(|i| m[i * DIM + i]).sum();
    println!("[RESULT] Compute: {:.2} ms, Trace: {}", t0.elapsed().as_secs_f64()*1000.0, trace);
}
