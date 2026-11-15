use std::time::Instant;
fn parse_json(s: &[u8]) -> usize {
    let mut depth = 0; let mut keys = 0;
    for i in 0..s.len() { if s[i]==b'{' { depth+=1; } else if s[i]==b'}' { depth-=1; } else if s[i]==b'"' && i>0 && s[i-1]!=b':' && depth>0 { keys+=1; } }
    keys
}
fn main() {
    let n = 10000;
    let tmpl = b"{\"name\":\"user\",\"age\":25,\"active\":true,\"score\":99.5,\"tags\":[\"a\",\"b\",\"c\"]}";
    let t0 = Instant::now();
    let mut total = 0;
    for _ in 0..n { total += parse_json(tmpl); }
    let e = t0.elapsed().as_secs_f64()*1000.0;
    println!("[RESULT] Compute: {:.2} ms, Parses: {}, TotalKeys: {}", e, n, total);
}
