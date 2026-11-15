#[derive(Clone, Copy)]
struct Record {
    id: i64,
    balance: i64,
    status: i64,
}

fn run_db_bench(count: usize) -> i64 {
    let mut table = vec![Record { id: 0, balance: 0, status: 0 }; count];

    for i in 0..count {
        table[i].id = i as i64;
        table[i].balance = ((i * 31 + 7) % 10000) as i64;
        table[i].status = (i % 3) as i64;
    }

    let mut checksum = 0i64;

    for q in 0..count {
        let key = (q * 7919) % count;
        checksum += table[key].balance;
    }

    for scan in 0..100 {
        let start_id = (scan * 887) % (count - 500);
        let end_id = start_id + 500;
        for r in start_id..end_id {
            if table[r].status == 1 {
                checksum += table[r].balance;
            }
        }
    }

    checksum
}

fn main() {
    let count = 100000;
    let res = run_db_bench(count);
    println!("DB Workload Complete: checksum={}", res);
}
