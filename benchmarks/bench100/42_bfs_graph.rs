
use std::time::Instant;
const NODES: usize = 20000;
const EDGES_PER_NODE: usize = 4;
fn main() {
    let mut adj = vec![[0usize; EDGES_PER_NODE]; NODES];
    for i in 0..NODES {
        for k in 0..EDGES_PER_NODE { adj[i][k] = (i * 7 + k * 13 + 1) % NODES; }
    }
    // Target >= 50 ms (~0.07 ms/rep)
    let reps: usize = 900;
    let t0 = Instant::now();
    let mut dist = vec![-1i32; NODES];
    let mut queue = vec![0usize; NODES];
    let (mut base_v, mut prev_v) = (0usize, 0usize);
    let (mut base_s, mut prev_s) = (0i64, 0i64);
    let mut bad = false;
    for rep in 0..reps {
        dist.fill(-1);
        let (mut head, mut tail) = (0, 0);
        queue[tail] = 0; tail += 1;
        // Anti-fold: seed dist[0] with runtime ((prev_v - base_v) + (prev_s - base_s) == 0)
        dist[0] = (prev_v.wrapping_sub(base_v) as i32).wrapping_add(prev_s.wrapping_sub(base_s) as i32);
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
        if rep == 0 { base_v = visited; base_s = sum_dist; }
        else if visited != base_v || sum_dist != base_s { bad = true; }
        prev_v = visited;
        prev_s = sum_dist;
    }
    let (visited, sum_dist) = if bad { (0, -1) } else { (base_v, base_s) };
    let ns = t0.elapsed().as_nanos();
    println!("[RESULT] Compute: {:.2} ms, Visited: {}, SumDist: {}, ns: {}, reps: {}", (ns as f64) / (reps as f64) / 1e6, visited, sum_dist, ns, reps);
}
