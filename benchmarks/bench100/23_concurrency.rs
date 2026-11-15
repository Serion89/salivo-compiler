use std::time::Instant;
use std::thread;
fn main() {
    let n = 1000;
    let t0 = Instant::now();
    let handles: Vec<_> = (0..n).map(|id| {
        thread::spawn(move || {
            let mut sum: i64 = 0;
            for i in 0..10000i64 { sum += id as i64 * i; }
            sum
        })
    }).collect();
    let total: i64 = handles.into_iter().map(|h| h.join().unwrap()).sum();
    let e = t0.elapsed().as_secs_f64()*1000.0;
    println!("[RESULT] Compute: {:.2} ms, Threads: {}, Checksum: {}", e, n, total);
}
