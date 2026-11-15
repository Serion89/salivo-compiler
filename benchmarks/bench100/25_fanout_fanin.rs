
use std::time::Instant;
fn work(id: i64) -> i64 {
    let mut res = id;
    for k in 0..50000 { res = (res*33 + k) & 2147483647; }
    res
}
fn main() {
    let workers = 500;
    let t0 = Instant::now();
    let mut total = 0;
    for i in 0..workers { total ^= work(i); }
    println!("[RESULT] Compute: {:.2} ms, Hash: {}", t0.elapsed().as_secs_f64()*1000.0, total);
}
