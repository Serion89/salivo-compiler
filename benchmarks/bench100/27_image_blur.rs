use std::time::Instant;
fn main() {
    let (w, h) = (1024usize, 1024usize);
    let mut src = vec![0u8; w*h];
    let mut dst = vec![0u8; w*h];
    for i in 0..w*h { src[i] = (i % 256) as u8; }
    let t0 = Instant::now();
    for y in 1..h-1 { for x in 1..w-1 {
        let mut sum = 0i32;
        for dy in -1i32..=1 { for dx in -1i32..=1 { sum += src[((y as i32+dy) as usize)*w+((x as i32+dx) as usize)] as i32; } }
        dst[y*w+x] = (sum / 9) as u8;
    }}
    let check: i64 = dst.iter().map(|&b| b as i64).sum();
    let e = t0.elapsed().as_secs_f64()*1000.0;
    println!("[RESULT] Compute: {:.2} ms, Pixels: {}, Checksum: {}", e, w*h, check);
}
