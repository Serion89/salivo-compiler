const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const n: u32 = 5000000;
    var timer = try std.time.Timer.start();
    var sum: f64 = 0.0;
    var i: u32 = 1;
    while (i <= n) : (i += 1) { const x: f64 = @floatFromInt(i); sum += x*x + x/3.14159 + 1.0/(x+1.0); }
    const ns = timer.read();
    const ms_f: f64 = @as(f64, @floatFromInt(ns)) / 1_000_000.0;
    try stdout.print("[RESULT] Compute: {d:.2} ms, Checksum: {d:.6}\n", .{ms_f, sum});
}
