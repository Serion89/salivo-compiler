fn process_strings(iterations: usize) -> usize {
    let mut checksum = 0;
    for i in 0..iterations {
        let raw = format!("   user_node_{}   ", i);
        let cleaned = raw.trim().to_uppercase();
        checksum += cleaned.len();
    }
    checksum
}

fn main() {
    let sum = process_strings(100000);
    println!("Processed 100,000 strings, checksum = {}", sum);
}
