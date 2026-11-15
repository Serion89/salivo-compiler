
use std::time::Instant;
fn main() {
    let n: i64 = 10000000;
    let mut state = 0usize;
    let mut transitions = [0i64; 8];
    let t0 = Instant::now();
    for i in 0..n {
        let event = (i ^ (i >> 3)) & 3;
        transitions[state] += 1;
        state = match state {
            0 => if event == 0 { 1 } else { 2 },
            1 => if event == 1 { 3 } else { 0 },
            2 => if event == 2 { 4 } else { 1 },
            3 => if event == 3 { 5 } else { 2 },
            4 => if event == 0 { 6 } else { 3 },
            5 => if event == 1 { 7 } else { 4 },
            6 => if event == 2 { 0 } else { 5 },
            7 => if event == 3 { 2 } else { 6 },
            _ => 0,
        };
    }
    let mut checksum: i64 = 0;
    for &t in &transitions { checksum = checksum.wrapping_mul(37).wrapping_add(t); }
    println!("[RESULT] Compute: {:.2} ms, State: {}, Checksum: {}", t0.elapsed().as_secs_f64()*1000.0, state, checksum);
}
