use std::time::Instant;

fn quicksort(buf: &mut [i64], mut low: isize, mut high: isize) {
    while low < high {
        let mid = low + (high - low) / 2;
        let pivot = buf[mid as usize];
        let mut i = low;
        let mut j = high;

        while i <= j {
            while buf[i as usize] < pivot { i += 1; }
            while buf[j as usize] > pivot { j -= 1; }
            if i <= j {
                buf.swap(i as usize, j as usize);
                i += 1;
                j -= 1;
            }
        }

        if j - low < high - i {
            if low < j { quicksort(buf, low, j); }
            low = i;
        } else {
            if i < high { quicksort(buf, i, high); }
            high = j;
        }
    }
}

fn main() {
    let count = 200000;
    let mut buf = vec![0i64; count];
    let mut rng: i64 = 123456789;
    for k in 0..count {
        rng = (rng.wrapping_mul(1103515245) + 12345) & 0x7FFFFFFF;
        buf[k] = rng;
    }

    let t0 = Instant::now();
    quicksort(&mut buf, 0, (count - 1) as isize);
    let elapsed = t0.elapsed().as_secs_f64() * 1000.0;

    let mut sorted = true;
    for k in 0..count - 1 {
        if buf[k] > buf[k + 1] {
            sorted = false;
        }
    }

    println!("[QUICKSORT] Elements: {}, Sorted: {}, Compute: {:.2} ms", count, sorted, elapsed);
}
