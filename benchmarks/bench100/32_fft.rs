
use std::time::Instant;
const N: usize = 16384;
const PI: f64 = 3.14159265358979323846;
fn main() {
    let mut rex = vec![0.0f64; N];
    let mut imx = vec![0.0f64; N];
    for i in 0..N { rex[i] = (i as f64 * 0.1).cos(); imx[i] = (i as f64 * 0.1).sin(); }
    let t0 = Instant::now();
    let mut j = 0;
    for i in 0..N-1 {
        if i < j { rex.swap(i, j); imx.swap(i, j); }
        let mut k = N >> 1;
        while k <= j { j -= k; k >>= 1; }
        j += k;
    }
    let mut len = 2;
    while len <= N {
        let ang = -2.0 * PI / (len as f64);
        let (wlen_r, wlen_i) = (ang.cos(), ang.sin());
        let mut i = 0;
        while i < N {
            let (mut w_r, mut w_i) = (1.0f64, 0.0f64);
            for k in 0..len/2 {
                let (u_r, u_i) = (rex[i + k], imx[i + k]);
                let v_r = rex[i + k + len/2] * w_r - imx[i + k + len/2] * w_i;
                let v_i = rex[i + k + len/2] * w_i + imx[i + k + len/2] * w_r;
                rex[i + k] = u_r + v_r; imx[i + k] = u_i + v_i;
                rex[i + k + len/2] = u_r - v_r; imx[i + k + len/2] = u_i - v_i;
                let nw_r = w_r * wlen_r - w_i * wlen_i;
                w_i = w_r * wlen_i + w_i * wlen_r;
                w_r = nw_r;
            }
            i += len;
        }
        len <<= 1;
    }
    let norm: f64 = rex.iter().zip(imx.iter()).map(|(r, i)| r*r + i*i).sum();
    println!("[RESULT] Compute: {:.2} ms, Norm: {:.2}", t0.elapsed().as_secs_f64()*1000.0, norm);
}
