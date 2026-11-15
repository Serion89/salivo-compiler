function fib(n) {
    if (n <= 1) return n;
    return fib(n - 1) + fib(n - 2);
}

const t0 = performance.now();
const res = fib(38);
const t1 = performance.now();
const ms = (t1 - t0).toFixed(2);
console.log(`RESULT: val=${res} compute_ms=${ms}`);
