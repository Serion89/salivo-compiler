
const std = @import("std");
const V: usize = 4000;
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    const alloc = gpa.allocator();
    const dist = try alloc.alloc(i32, V); defer alloc.free(dist);
    const visited = try alloc.alloc(bool, V); defer alloc.free(visited);
    var timer = try std.time.Timer.start();
    @memset(dist, 2000000000);
    @memset(visited, false);
    dist[0] = 0;
    for (0..V-1) |_| {
        var min_d: i32 = 2000000000;
        var u_opt: ?usize = null;
        for (0..V) |v| {
            if (!visited[v] and dist[v] <= min_d) { min_d = dist[v]; u_opt = v; }
        }
        const u = if (u_opt) |u_val| (if (min_d < 2000000000) u_val else break) else break;
        visited[u] = true;
        const targets = [_]usize{ (u + 1) % V, (u + 7) % V, (u + 31) % V };
        const weights = [_]i32{ 10 + @as(i32, @intCast(u & 15)), 25 + @as(i32, @intCast(u & 31)), 50 + @as(i32, @intCast(u & 63)) };
        for (0..3) |k| {
            const v = targets[k];
            const w = weights[k];
            if (!visited[v] and dist[u] + w < dist[v]) dist[v] = dist[u] + w;
        }
    }
    var total: i64 = 0;
    for (dist) |d| { if (d < 2000000000) total += d; }
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, TotalDist: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, total});
}
