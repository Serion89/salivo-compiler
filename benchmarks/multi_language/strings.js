function process_strings(iterations) {
    let checksum = 0;
    for (let i = 0; i < iterations; i++) {
        const raw = `   user_node_${i}   `;
        const cleaned = raw.trim().toUpperCase();
        checksum += cleaned.length;
    }
    return checksum;
}

const sum = process_strings(100000);
console.log(`Processed 100,000 strings, checksum = ${sum}`);
