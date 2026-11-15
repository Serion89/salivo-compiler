fn run_image_blur(w: usize, h: usize) -> i64 {
    let count = w * h;
    let mut src = vec![0i64; count];
    let mut dst = vec![0i64; count];

    for y in 0..h {
        for x in 0..w {
            src[y * w + x] = ((y * 33 + x * 19) % 256) as i64;
        }
    }

    for y in 1..(h - 1) {
        for x in 1..(w - 1) {
            let mut sum = 0i64;
            for dy in [-1isize, 0, 1] {
                for dx in [-1isize, 0, 1] {
                    let ny = (y as isize + dy) as usize;
                    let nx = (x as isize + dx) as usize;
                    sum += src[ny * w + nx];
                }
            }
            dst[y * w + x] = sum / 9;
        }
    }

    let mut checksum = 0i64;
    for y in 1..(h - 1) {
        for x in 1..(w - 1) {
            checksum += dst[y * w + x];
        }
    }

    checksum
}

fn main() {
    let w = 1024;
    let h = 1024;
    let chk = run_image_blur(w, h);
    println!("Image Blur Complete: checksum={}", chk);
}
