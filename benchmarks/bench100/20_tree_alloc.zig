const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const n: usize = 500000;
    var timer = try std.time.Timer.start();
    var total: i64 = 0;
    const alloc = std.heap.page_allocator;
    for (0..n) |i| {
        const p = try alloc.alloc(u8, 256);
        defer alloc.free(p);
        p[0] = @intCast(i & 0xFF); p[255] = @intCast((i >> 8) & 0xFF);
        total += @as(i64, p[0]) + @as(i64, p[255]);
    }
    const ns = timer.read();
    const ms_f: f64 = @as(f64, @floatFromInt(ns)) / 1_000_000.0;
    try stdout.print("[RESULT] Compute: {d:.2} ms, Checksum: {d}\n", .{ms_f, total});
}
