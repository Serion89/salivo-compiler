#[inline(never)]
fn run_djb2(count: i64) -> i64 {
    let mut hash = 5381i64;
    let mut i = 0;
    while i < count {
        let ch = (i * 17 + 5) % 128;
        hash = hash * 33 + ch;
        if hash < 0 {
            hash = -hash;
        }
        hash %= 2147483647;
        i += 1;
    }
    hash
}

fn main() {
    let count = 20000000;
    let h = run_djb2(count);
    println!("DJB2 Complete: hash={}", h);
}
