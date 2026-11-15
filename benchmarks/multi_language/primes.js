function is_prime(n) {
    if (n <= 1) return false;
    let d = 2;
    while (d * d <= n) {
        if (n % d === 0) return false;
        d++;
    }
    return true;
}

function count_primes(limit) {
    let count = 0;
    for (let i = 2; i <= limit; i++) {
        if (is_prime(i)) count++;
    }
    return count;
}

const total = count_primes(100000);
console.log(`Primes up to 100,000 = ${total}`);
