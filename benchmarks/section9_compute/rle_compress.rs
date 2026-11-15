fn run_rle_bench(count: usize) -> i64 {
    let mut raw = vec![0i64; count];
    let mut comp = vec![0i64; count * 2];
    let mut decomp = vec![0i64; count];

    let mut i = 0;
    let mut val = 65i64;
    while i < count {
        let run_len = (i * 7 + 13) % 40 + 1;
        for k in 0..run_len {
            if i + k < count {
                raw[i + k] = val;
            }
        }
        val = (val + 1) % 256;
        i += run_len;
    }

    let mut in_pos = 0;
    let mut out_pos = 0;
    while in_pos < count {
        let cur = raw[in_pos];
        let mut run = 1;
        while in_pos + run < count && raw[in_pos + run] == cur && run < 255 {
            run += 1;
        }
        comp[out_pos] = run as i64;
        comp[out_pos + 1] = cur;
        out_pos += 2;
        in_pos += run;
    }

    let mut d_in = 0;
    let mut d_out = 0;
    while d_in < out_pos {
        let rlen = comp[d_in] as usize;
        let bval = comp[d_in + 1];
        for j in 0..rlen {
            decomp[d_out + j] = bval;
        }
        d_out += rlen;
        d_in += 2;
    }

    let mut checksum = 0i64;
    for v in 0..count {
        if raw[v] == decomp[v] {
            checksum += decomp[v] % 100;
        }
    }

    checksum
}

fn main() {
    let count = 500000;
    let chk = run_rle_bench(count);
    println!("RLE Compress Complete: checksum={}", chk);
}
