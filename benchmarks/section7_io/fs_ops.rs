use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};

fn run_fs_bench(path: &str, records: usize) -> std::io::Result<i64> {
    {
        let mut f = File::create(path)?;
        for rec in 0..records {
            let mut buf = [0u8; 64];
            for b in 0..64 {
                buf[b] = ((rec * 7 + b * 13) % 256) as u8;
            }
            f.write_all(&buf)?;
        }
        f.flush()?;
    }

    let mut fr = File::open(path)?;
    let mut checksum = 0i64;
    for q in 0..1000 {
        let rec_idx = (q * 37) % records;
        fr.seek(SeekFrom::Start((rec_idx * 64) as u64))?;
        let mut buf = [0u8; 64];
        fr.read_exact(&mut buf)?;
        for val in buf {
            checksum += val as i64;
        }
    }
    Ok(checksum)
}

fn main() {
    let path = "fs_bench.dat";
    let records = 2000;
    let chk = run_fs_bench(path, records).unwrap();
    println!("FS Ops Complete: checksum={}", chk);
}
