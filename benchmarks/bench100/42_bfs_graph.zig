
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
    var timer = try std.time.Timer.start();
    @memset(dist, -1);
    var head: usize = 0; var tail: usize = 0;
    queue[tail] = 0; tail += 1;
    dist[0] = 0;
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
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Visited: {d}, SumDist: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, visited, sum_dist});
}
