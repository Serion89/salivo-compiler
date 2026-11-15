const count = 1000000;
const t0 = performance.now();

const m = new Map();
for (let i = 0; i < count; i++) {
    m.set(i, i * 2 + 1);
}

let sum = 0;
for (let q = 0; q < count; q++) {
    sum += m.get(q);
}

const t1 = performance.now();
const ms = (t1 - t0).toFixed(2);
console.log(`RESULT: sum=${sum} compute_ms=${ms}`);
