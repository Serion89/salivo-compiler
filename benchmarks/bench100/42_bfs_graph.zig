
const std = @import("std");
const NODES: usize = 20000;
const EDGES_PER_NODE: usize = 4;
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    const alloc = gpa.allocator();
    const adj = try alloc.alloc([EDGES_PER_NODE]usize, NODES); defer alloc.free(adj);
    for (0..NODES) |i| {
        for (0..EDGES_PER_NODE) |k| { adj[i][k] = (i * 7 + k * 13 + 1) % NODES; }
    }
    const dist = try alloc.alloc(i32, NODES); defer alloc.free(dist);
    const queue = try alloc.alloc(usize, NODES); defer alloc.free(queue);
    // Target >= 50 ms (~0.07 ms/rep)
    const reps: u64 = 900;
    var timer = try std.time.Timer.start();
    var base_v: usize = 0;
    var prev_v: usize = 0;
    var base_s: i64 = 0;
    var prev_s: i64 = 0;
    var bad = false;
    var rep: u64 = 0;
    while (rep < reps) : (rep += 1) {
        @memset(dist, -1);
        var head: usize = 0; var tail: usize = 0;
        queue[tail] = 0; tail += 1;
        // Anti-fold: seed dist[0] with runtime ((prev_v - base_v) + (prev_s - base_s) == 0)
        dist[0] = @intCast(@as(i64, @intCast(prev_v)) - @as(i64, @intCast(base_v)) + (prev_s - base_s));
        var visited: usize = 0;
        while (head < tail) {
            const u = queue[head]; head += 1;
            visited += 1;
            for (0..EDGES_PER_NODE) |k| {
                const v = adj[u][k];
                if (dist[v] == -1) {
                    dist[v] = dist[u] + 1;
                    queue[tail] = v; tail += 1;
                }
            }
        }
        var sum_dist: i64 = 0;
        for (dist) |d| { if (d > 0) sum_dist += d; }
        if (rep == 0) {
            base_v = visited;
            base_s = sum_dist;
        } else if (visited != base_v or sum_dist != base_s) {
            bad = true;
        }
        prev_v = visited;
        prev_s = sum_dist;
    }
    const visited: i64 = if (bad) -1 else @intCast(base_v);
    const sum_dist: i64 = if (bad) -1 else base_s;
    const ns = timer.read();
    const avg_ns = ns / reps;
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Visited: {d}, SumDist: {d}, ns: {d}, reps: {d}\n", .{avg_ns / 1_000_000, (avg_ns % 1_000_000) / 10_000, visited, sum_dist, ns, reps});
}
