function countPrimes(limit) {
    const flags = new Uint8Array(limit);
    flags.fill(1);
    flags[0] = 0;
    flags[1] = 0;

    for (let p = 2; p * p < limit; p++) {
        if (flags[p] === 1) {
            for (let mult = p * p; mult < limit; mult += p) {
                flags[mult] = 0;
            }
        }
    }

    let count = 0;
    for (let j = 2; j < limit; j++) {
        if (flags[j] === 1) {
            count++;
        }
    }
    return count;
}

const limit = 20000000;
const t0 = performance.now();
const total = countPrimes(limit);
const t1 = performance.now();
const ms = (t1 - t0).toFixed(2);
console.log(`RESULT: count=${total} compute_ms=${ms}`);
