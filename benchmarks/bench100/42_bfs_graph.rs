
use std::time::Instant;
const NODES: usize = 20000;
const EDGES_PER_NODE: usize = 4;
fn main() {
    let mut adj = vec![[0usize; EDGES_PER_NODE]; NODES];
    for i in 0..NODES {
        for k in 0..EDGES_PER_NODE { adj[i][k] = (i * 7 + k * 13 + 1) % NODES; }
    }
    let t0 = Instant::now();
    let mut dist = vec![-1i32; NODES];
    let mut queue = vec![0usize; NODES];
    let (mut head, mut tail) = (0, 0);
    queue[tail] = 0; tail += 1;
    dist[0] = 0;
    let mut visited = 0;
    while head < tail {
        let u = queue[head]; head += 1;
        visited += 1;
        for k in 0..EDGES_PER_NODE {
            let v = adj[u][k];
            if dist[v] == -1 {
                dist[v] = dist[u] + 1;
                queue[tail] = v; tail += 1;
            }
        }
    }
    let sum_dist: i64 = dist.iter().filter(|&&d| d > 0).map(|&d| d as i64).sum();
    println!("[RESULT] Compute: {:.2} ms, Visited: {}, SumDist: {}", t0.elapsed().as_secs_f64()*1000.0, visited, sum_dist);
}
