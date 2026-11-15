function fib(n) {
    if (n <= 1) return n;
    return fib(n - 1) + fib(n - 2);
}

const result = fib(36);
console.log(`Fib(36) = ${result}`);
