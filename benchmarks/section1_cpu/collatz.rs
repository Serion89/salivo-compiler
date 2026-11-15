#[inline(never)]
fn collatz_len(n: i64) -> i64 {
    let mut steps = 0;
    let mut val = n;
    while val > 1 {
        if val % 2 == 0 {
            val /= 2;
        } else {
            val = 3 * val + 1;
        }
        steps += 1;
    }
    steps
}

#[inline(never)]
fn run_collatz(limit: i64) -> i64 {
    let mut max_steps = 0;
    let mut total_steps = 0;
    let mut i = 1;
    while i <= limit {
        let s = collatz_len(i);
        if s > max_steps {
            max_steps = s;
        }
        total_steps += s;
        i += 1;
    }
    total_steps
}

fn main() {
    let limit = 3000000;
    let res = run_collatz(limit);
    println!("Collatz Complete: total={}", res);
}
