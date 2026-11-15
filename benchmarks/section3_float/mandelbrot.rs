#[inline(never)]
fn compute_mandelbrot(width: usize, height: usize, max_iter: usize) -> usize {
    let mut total_escaped = 0;
    for y in 0..height {
        let ci = (y as f64 * 2.0 / height as f64) - 1.0;
        for x in 0..width {
            let cr = (x as f64 * 3.0 / width as f64) - 2.0;
            let mut zr = 0.0f64;
            let mut zi = 0.0f64;
            let mut iter = 0;
            let mut escaped = false;
            while iter < max_iter && !escaped {
                let zr2 = zr * zr;
                let zi2 = zi * zi;
                if zr2 + zi2 > 4.0 {
                    escaped = true;
                } else {
                    zi = 2.0 * zr * zi + ci;
                    zr = zr2 - zi2 + cr;
                    iter += 1;
                }
            }
            if escaped {
                total_escaped += 1;
            }
        }
    }
    total_escaped
}

fn main() {
    let w = 1500;
    let h = 1500;
    let max_iter = 500;
    let escaped = compute_mandelbrot(w, h, max_iter);
    println!("Mandelbrot Complete: escaped={}", escaped);
}
