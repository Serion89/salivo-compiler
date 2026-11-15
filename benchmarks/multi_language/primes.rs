fn is_prime(n: i64) -> bool {
    if n <= 1 {
        return false;
    }
    let mut d = 2;
    while d * d <= n {
        if n % d == 0 {
            return false;
        }
        d += 1;
    }
    true
}

fn count_primes(limit: i64) -> i64 {
    let mut count = 0;
    let mut i = 2;
    while i <= limit {
        if is_prime(i) {
            count += 1;
        }
        i += 1;
    }
    count
}

fn main() {
    let total = count_primes(100000);
    println!("Primes up to 100,000 = {}", total);
}
