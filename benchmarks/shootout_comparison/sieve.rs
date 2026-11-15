use std::time::Instant;

#[inline(never)]
fn count_primes(limit: usize) -> usize {
    let mut flags = vec![1u8; limit];
    flags[0] = 0;
    flags[1] = 0;

    let mut p = 2;
    while p * p < limit {
        if flags[p] == 1 {
            let mut mult = p * p;
            while mult < limit {
                flags[mult] = 0;
                mult += p;
            }
        }
        p += 1;
    }

    let mut count = 0;
    let mut j = 2;
    while j < limit {
        if flags[j] == 1 {
            count += 1;
        }
        j += 1;
    }
    count
}

fn main() {
    let limit = 20_000_000;
    let t0 = Instant::now();
    let total = count_primes(limit);
    let dur = t0.elapsed();
    let ms = dur.as_secs_f64() * 1000.0;
    println!("RESULT: count={} compute_ms={:.2}", total, ms);
}
