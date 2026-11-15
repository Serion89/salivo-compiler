
use std::time::Instant;
fn merge_sort(a: &mut [i64], b: &mut [i64], n: usize) {
    let mut width = 1;
    while width < n {
        let mut i = 0;
        while i < n {
            let left = i;
            let mid = std::cmp::min(i + width, n);
            let right = std::cmp::min(i + 2 * width, n);
            let (mut l, mut r, mut k) = (left, mid, left);
            while l < mid && r < right {
                if a[l] <= a[r] { b[k] = a[l]; l += 1; }
                else { b[k] = a[r]; r += 1; }
                k += 1;
            }
            while l < mid { b[k] = a[l]; l += 1; k += 1; }
            while r < right { b[k] = a[r]; r += 1; k += 1; }
            i += 2 * width;
        }
        a.copy_from_slice(b);
        width <<= 1;
    }
}
fn main() {
    let n = 100000;
    let mut a: Vec<i64> = (0..n).map(|i| (i as i64).wrapping_mul(2654435761) & 0xFFFFFF).collect();
    let mut b = vec![0i64; n];
    let t0 = Instant::now();
    merge_sort(&mut a, &mut b, n);
    let checksum = a[0] + a[n/2] + a[n-1];
    println!("[RESULT] Compute: {:.2} ms, Checksum: {}", t0.elapsed().as_secs_f64()*1000.0, checksum);
}
