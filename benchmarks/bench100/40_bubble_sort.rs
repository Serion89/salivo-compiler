
use std::time::Instant;
const ARRAYS: usize = 2000;
const LEN: usize = 200;
fn main() {
    let mut arr = [0i32; LEN];
    let t0 = Instant::now();
    let mut checksum: i64 = 0;
    for a in 0..ARRAYS {
        for i in 0..LEN { arr[i] = ((a * 1000 + i * 37 + 13) % 9973) as i32; }
        for i in 0..LEN-1 {
            let mut swapped = false;
            for j in 0..LEN-i-1 {
                if arr[j] > arr[j+1] {
                    arr.swap(j, j+1);
                    swapped = true;
                }
            }
            if !swapped { break; }
        }
        checksum += (arr[0] + arr[LEN-1]) as i64;
    }
    println!("[RESULT] Compute: {:.2} ms, Checksum: {}", t0.elapsed().as_secs_f64()*1000.0, checksum);
}
