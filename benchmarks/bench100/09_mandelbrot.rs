
use std::time::Instant;
fn main() {
    let (w, h, max_iter) = (1500, 1500, 500);
    let t0 = Instant::now();
    let mut count = 0;
    for y in 0..h {
        let ci = (y as f64 * 2.0 / h as f64) - 1.0;
        for x in 0..w {
            let cr = (x as f64 * 3.0 / w as f64) - 2.0;
            let (mut zr, mut zi, mut iter) = (0.0f64, 0.0f64, 0);
            while iter < max_iter {
                let (zr2, zi2) = (zr*zr, zi*zi);
                if zr2 + zi2 > 4.0 { break; }
                zi = 2.0*zr*zi + ci; zr = zr2 - zi2 + cr; iter += 1;
            }
            if iter == max_iter { count += 1; }
        }
    }
    println!("[RESULT] Compute: {:.2} ms, InSet: {}", t0.elapsed().as_secs_f64()*1000.0, count);
}
