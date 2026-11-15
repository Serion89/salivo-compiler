const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const n: usize = 1000;
    var results: [1000]i64 = undefined;
    var timer = try std.time.Timer.start();
    var threads: [1000]std.Thread = undefined;
    for (0..n) |id| {
        threads[id] = try std.Thread.spawn(.{}, struct {
            fn run(res: *i64, tid: usize) void {
                var sum: i64 = 0;
                for (0..10000) |i| { sum +%= @as(i64, @intCast(tid)) *% @as(i64, @intCast(i)); }
                res.* = sum;
            }
        }.run, .{&results[id], id});
    }
    for (0..n) |id| { threads[id].join(); }
    var total: i64 = 0; for (results) |v| { total +%= v; }
    const ns = timer.read();
    const ms_f: f64 = @as(f64, @floatFromInt(ns)) / 1_000_000.0;
    try stdout.print("[RESULT] Compute: {d:.2} ms, Threads: {d}, Checksum: {d}\n", .{ms_f, n, total});
}
