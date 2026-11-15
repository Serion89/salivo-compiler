const std = @import("std");

pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const n: usize = 500000;
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    const alloc = gpa.allocator();
    var map = std.StringHashMap(i64).init(alloc);
    defer map.deinit();
    try map.ensureTotalCapacity(n);

    var keys = try alloc.alloc([20]u8, n);
    defer alloc.free(keys);

    var timer = try std.time.Timer.start();
    for (0..n) |i| {
        const k = std.fmt.bufPrint(&keys[i], "key_{d}", .{i}) catch unreachable;
        map.putAssumeCapacity(k, @as(i64, @intCast(i * 7)));
    }
    var sum: i64 = 0;
    for (0..n) |i| {
        var buf: [20]u8 = undefined;
        const k = std.fmt.bufPrint(&buf, "key_{d}", .{i}) catch unreachable;
        if (map.get(k)) |v| {
            sum += v;
        }
    }
    const ns = timer.read();
    const ms_f: f64 = @as(f64, @floatFromInt(ns)) / 1_000_000.0;
    try stdout.print("[RESULT] Compute: {d:.2} ms, Entries: {d}, Checksum: {d}\n", .{ms_f, n, sum});
}
