function runMatmul(n) {
    const count = n * n;
    const a = new Float64Array(count);
    const b = new Float64Array(count);
    const c = new Float64Array(count);

    for (let i = 0; i < n; i++) {
        for (let j = 0; j < n; j++) {
            const offset = i * n + j;
            a[offset] = ((i + j) % 100) * 0.01;
            b[offset] = ((i * j) % 100) * 0.01;
            c[offset] = 0.0;
        }
    }

    const t0 = performance.now();

    for (let i = 0; i < n; i++) {
        for (let j = 0; j < n; j++) {
            let sum = 0.0;
            for (let k = 0; k < n; k++) {
                sum += a[i * n + k] * b[k * n + j];
            }
            c[i * n + j] = sum;
        }
    }

    const t1 = performance.now();
    const ms = (t1 - t0).toFixed(2);

    const checksum = c[0] + c[(n - 1) * n + (n - 1)];
    console.log(`RESULT: chk=${checksum.toFixed(6)} compute_ms=${ms}`);
    return checksum;
}

runMatmul(400);
