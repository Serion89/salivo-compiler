
use std::time::Instant;
fn main() {
    let limit: i64 = 3000000;
    let mut max_steps = 0; let mut max_num = 0;
    let t0 = Instant::now();
    for i in 1..=limit {
        let mut n = i; let mut steps = 0;
        while n != 1 {
            if (n & 1) == 0 { n /= 2; } else { n = 3*n + 1; }
            steps += 1;
        }
        if steps > max_steps { max_steps = steps; max_num = i; }
    }
    println!("[RESULT] Compute: {:.2} ms, Num: {}, Steps: {}", t0.elapsed().as_secs_f64()*1000.0, max_num, max_steps);
}
