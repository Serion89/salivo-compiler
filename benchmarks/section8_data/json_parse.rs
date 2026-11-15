#[inline(always)]
fn skip_whitespace(s: &[u8], mut pos: usize, slen: usize) -> usize {
    while pos < slen && (s[pos] == b' ' || s[pos] == b'\n' || s[pos] == b'\r' || s[pos] == b'\t') {
        pos += 1;
    }
    pos
}

#[inline(always)]
fn parse_int_val(s: &[u8], mut pos: usize, slen: usize) -> i64 {
    let mut res = 0i64;
    while pos < slen && s[pos] >= b'0' && s[pos] <= b'9' {
        res = res * 10 + (s[pos] - b'0') as i64;
        pos += 1;
    }
    res
}

fn run_json_bench(count: usize) -> i64 {
    let mut checksum = 0i64;
    for i in 0..count {
        let json = format!("{{\"id\":{},\"code\":{},\"tag\":\"verified_record\"}}", i, (i * 17) % 500);
        let s = json.as_bytes();
        let slen = s.len();
        let mut pos = skip_whitespace(s, 0, slen);
        if s[pos] == b'{' {
            pos += 1;
            while pos < slen && s[pos] != b'}' {
                pos = skip_whitespace(s, pos, slen);
                if s[pos] == b'"' {
                    pos += 1;
                    while pos < slen && s[pos] != b'"' { pos += 1; }
                    pos += 1; // closing quote
                    pos = skip_whitespace(s, pos, slen);
                    if s[pos] == b':' {
                        pos += 1;
                        pos = skip_whitespace(s, pos, slen);
                        let val_ch = s[pos];
                        if val_ch == b'"' {
                            pos += 1;
                            let vstart = pos;
                            while pos < slen && s[pos] != b'"' { pos += 1; }
                            let vlen = pos - vstart;
                            pos += 1;
                            checksum += vlen as i64;
                        } else if val_ch >= b'0' && val_ch <= b'9' {
                            let n = parse_int_val(s, pos, slen);
                            checksum += n;
                            while pos < slen && s[pos] >= b'0' && s[pos] <= b'9' {
                                pos += 1;
                            }
                        }
                    }
                }
                pos = skip_whitespace(s, pos, slen);
                if pos < slen && s[pos] == b',' {
                    pos += 1;
                }
            }
        }
    }
    checksum
}

fn main() {
    let count = 50000;
    let chk = run_json_bench(count);
    println!("JSON Parse Complete: checksum={}", chk);
}
