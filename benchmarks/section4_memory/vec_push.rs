#[inline(never)]
fn run_vec_push(count: usize) -> i64 {
    let mut v: Vec<i64> = Vec::new();
    for i in 0..count {
        v.push((i * 3 + 1) as i64);
    }

    let mut checksum = 0i64;
    for j in 0..count {
        checksum += v[j] % 100;
    }
    checksum
}

fn main() {
    let n = 2000000;
    let chk = run_vec_push(n);
    println!("Vec Push Complete: checksum={}", chk);
}
