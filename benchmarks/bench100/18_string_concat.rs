use std::time::Instant;
fn main() {
    let n = 100000;
    let t0 = Instant::now();
    let mut s = String::with_capacity(n * 12);
    for i in 0..n { s.push_str(&format!("item_{},", i)); }
    let count = s.chars().filter(|&c| c == ',').count();
    let e = t0.elapsed().as_secs_f64()*1000.0;
    println!("[RESULT] Compute: {:.2} ms, Length: {}, Commas: {}", e, s.len(), count);
}
