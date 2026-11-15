
use std::time::Instant;
fn sift(a: &mut [i64], mut root: usize, end: usize) {
    while root*2 + 1 <= end {
        let mut child = root*2 + 1;
        if child+1 <= end && a[child] < a[child+1] { child += 1; }
        if a[root] < a[child] { a.swap(root, child); root = child; } else { break; }
    }
}
fn main() {
    let n = 100000;
    let mut a = vec![0i64; n];
    let mut seed: i64 = 987654321;
    for i in 0..n { seed = (seed*1103515245 + 12345) & 2147483647; a[i] = seed; }
    let t0 = Instant::now();
    for s in (0..=(n-2)/2).rev() { sift(&mut a, s, n-1); }
    for e in (1..n).rev() { a.swap(0, e); sift(&mut a, 0, e-1); }
    println!("[RESULT] Compute: {:.2} ms, Checksum: {}", t0.elapsed().as_secs_f64()*1000.0, a[0]);
}
