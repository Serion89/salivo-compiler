
use std::time::Instant;
const STACK_CAP: usize = 10000;
fn main() {
    let ops = 5000000;
    let mut stack = [0i64; STACK_CAP];
    let mut sp = 0usize;
    let t0 = Instant::now();
    let mut checksum: i64 = 0;
    for i in 0..ops {
        if (i & 3) != 0 && sp < STACK_CAP {
            stack[sp] = i as i64; sp += 1;
        } else if sp > 0 {
            sp -= 1; checksum ^= stack[sp];
        }
    }
    while sp > 0 { sp -= 1; checksum ^= stack[sp]; }
    println!("[RESULT] Compute: {:.2} ms, Checksum: {}", t0.elapsed().as_secs_f64()*1000.0, checksum);
}
