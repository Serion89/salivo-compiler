
use std::time::Instant;
const V: usize = 4000;
fn main() {
    let t0 = Instant::now();
    let mut dist = vec![2000000000i32; V];
    let mut visited = vec![false; V];
    dist[0] = 0;
    for _ in 0..V-1 {
        let mut min_d = 2000000000i32;
        let mut u = None;
        for v in 0..V {
            if !visited[v] && dist[v] <= min_d { min_d = dist[v]; u = Some(v); }
        }
        let u = match u { Some(node) if min_d < 2000000000 => node, _ => break };
        visited[u] = true;
        let targets = [(u + 1) % V, (u + 7) % V, (u + 31) % V];
        let weights = [10 + ((u & 15) as i32), 25 + ((u & 31) as i32), 50 + ((u & 63) as i32)];
        for k in 0..3 {
            let v = targets[k];
            let w = weights[k];
            if !visited[v] && dist[u] + w < dist[v] { dist[v] = dist[u] + w; }
        }
    }
    let total: i64 = dist.iter().filter(|&&d| d < 2000000000).map(|&d| d as i64).sum();
    println!("[RESULT] Compute: {:.2} ms, TotalDist: {}", t0.elapsed().as_secs_f64()*1000.0, total);
}
