#[inline(never)]
fn count_primes_sieve(n: usize) -> usize {
    let mut flags = vec![1i64; n];
    flags[0] = 0;
    flags[1] = 0;

    let mut p = 2;
    while p * p < n {
        if flags[p] == 1 {
            let mut mult = p * p;
            while mult < n {
                flags[mult] = 0;
                mult += p;
            }
        }
        p += 1;
    }

    let mut count = 0;
    let mut j = 2;
    while j < n {
        if flags[j] == 1 {
            count += 1;
        }
        j += 1;
    }
    count
}

fn main() {
    let limit = 10000000;
    let total = count_primes_sieve(limit);
    println!("Prime Sieve Complete: count={}", total);
}
