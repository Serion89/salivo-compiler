
use std::time::Instant;
fn main() {
    let limit = 10000000;
    let t0 = Instant::now();
    let mut prime = vec![1u8; limit + 1];
    prime[0] = 0; prime[1] = 0;
    let mut p = 2;
    while p * p <= limit {
        if prime[p] == 1 {
            let mut m = p * p;
            while m <= limit { prime[m] = 0; m += p; }
        }
        p += 1;
    }
    let count = prime.iter().filter(|&&x| x == 1).count();
    println!("[RESULT] Compute: {:.2} ms, Primes: {}", t0.elapsed().as_secs_f64()*1000.0, count);
}
