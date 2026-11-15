use std::time::Instant;
use std::sync::mpsc;
use std::thread;
fn main() {
    let n = 200000i64;
    let (tx, rx) = mpsc::sync_channel(1024);
    let t0 = Instant::now();
    thread::spawn(move || { for i in 0..n { tx.send(i).unwrap(); } });
    let mut sum: i64 = 0;
    for v in rx { sum += (v % 1000); }
    let e = t0.elapsed().as_secs_f64()*1000.0;
    println!("[RESULT] Compute: {:.2} ms, Messages: {}, Checksum: {}", e, n, sum);
}
