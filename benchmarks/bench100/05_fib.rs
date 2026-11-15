
use std::time::Instant;
fn fib(n: i64) -> i64 { if n <= 1 { n } else { fib(n-1) + fib(n-2) } }
fn main() {
    let t0 = Instant::now();
    let r = fib(40);
    println!("[RESULT] Compute: {:.2} ms, Fib: {}", t0.elapsed().as_secs_f64()*1000.0, r);
}
