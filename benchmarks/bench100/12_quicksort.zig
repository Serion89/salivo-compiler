const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const count: usize = 200000;
    var buf: [200000]i64 = undefined;
    var rng: i64 = 123456789;
    for (0..count) |k| { rng = (rng *% 1103515245 +% 12345) & 0x7FFFFFFF; buf[k] = rng; }
    var timer = try std.time.Timer.start();
    std.mem.sort(i64, &buf, {}, std.sort.asc(i64));
    const ns = timer.read();
    var sorted = true;
    for (0..count-1) |k| { if (buf[k] > buf[k+1]) { sorted = false; break; } }
    const ms_f: f64 = @as(f64, @floatFromInt(ns)) / 1_000_000.0;
    try stdout.print("[RESULT] Compute: {d:.2} ms, Sorted: {}, Elements: {d}\n", .{ms_f, sorted, count});
}
