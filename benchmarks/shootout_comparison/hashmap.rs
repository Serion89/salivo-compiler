use std::collections::HashMap;
use std::time::Instant;

fn main() {
    let count: i64 = 1_000_000;
    let t0 = Instant::now();

    let mut map = HashMap::with_capacity(count as usize);
    for i in 0..count {
        map.insert(i, i * 2 + 1);
    }

    let mut sum: i64 = 0;
    for q in 0..count {
        sum += map.get(&q).copied().unwrap_or(0);
    }

    let dur = t0.elapsed();
    let ms = dur.as_secs_f64() * 1000.0;
    println!("RESULT: sum={} compute_ms={:.2}", sum, ms);
}
