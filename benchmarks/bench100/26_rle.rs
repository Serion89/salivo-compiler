use std::time::Instant;
fn main() {
    let sz = 1024*1024;
    let data: Vec<u8> = (0..sz).map(|i| if i % 5 < 3 { b'A' } else { b'A' + (i % 26) as u8 }).collect();
    let t0 = Instant::now();
    let mut enc = Vec::with_capacity(sz*2);
    let mut i = 0;
    while i < sz { let ch = data[i]; let mut run = 1; while i+run < sz && data[i+run] == ch && run < 255 { run += 1; } enc.push(ch); enc.push(run as u8); i += run; }
    let mut dec = Vec::with_capacity(sz);
    for chunk in enc.chunks(2) { for _ in 0..chunk[1] { dec.push(chunk[0]); } }
    let ok = dec == data;
    let e = t0.elapsed().as_secs_f64()*1000.0;
    println!("[RESULT] Compute: {:.2} ms, Original: {}, Encoded: {}, Match: {}", e, sz, enc.len(), ok);
}
