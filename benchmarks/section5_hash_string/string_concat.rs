#[inline(never)]
fn run_string_bench(count: usize) -> usize {
    let mut total_len = 0;
    for i in 0..count {
        let num_str = i.to_string();
        let formatted = format!("record_id_{}", num_str);
        total_len += formatted.len();
    }
    total_len
}

fn main() {
    let count = 50000;
    let res = run_string_bench(count);
    println!("String Benchmark Complete: total_len={}", res);
}
