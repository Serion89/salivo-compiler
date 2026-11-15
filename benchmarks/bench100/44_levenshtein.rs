
use std::time::Instant;
const PAIRS: usize = 1000;
const LEN: usize = 32;
fn main() {
    let mut s1 = [0u8; LEN];
    let mut s2 = [0u8; LEN];
    let mut dp = [[0i32; LEN + 1]; LEN + 1];
    let t0 = Instant::now();
    let mut total_dist: i64 = 0;
    for p in 0..PAIRS {
        for i in 0..LEN {
            s1[i] = b'A' + ((p * 7 + i * 13) % 26) as u8;
            s2[i] = b'A' + ((p * 11 + i * 17) % 26) as u8;
        }
        for i in 0..=LEN { dp[i][0] = i as i32; }
        for j in 0..=LEN { dp[0][j] = j as i32; }
        for i in 1..=LEN {
            for j in 1..=LEN {
                let cost = if s1[i-1] == s2[j-1] { 0 } else { 1 };
                let del = dp[i-1][j] + 1;
                let ins = dp[i][j-1] + 1;
                let sub = dp[i-1][j-1] + cost;
                dp[i][j] = del.min(ins).min(sub);
            }
        }
        total_dist += dp[LEN][LEN] as i64;
    }
    println!("[RESULT] Compute: {:.2} ms, TotalDist: {}", t0.elapsed().as_secs_f64()*1000.0, total_dist);
}
