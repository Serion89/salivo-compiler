use std::time::Instant;

#[inline(never)]
fn fib(n: i64) -> i64 {
    if n <= 1 {
        return n;
    }
    fib(n - 1) + fib(n - 2)
}

fn main() {
    let t0 = Instant::now();
    let res = fib(38);
    let dur = t0.elapsed();
    let ms = dur.as_secs_f64() * 1000.0;
    println!("RESULT: val={} compute_ms={:.2}", res, ms);
}
