
const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const n: i64 = 10000000;
    var seed: u64 = 123456789;
    var timer = try std.time.Timer.start();
    var in_circle: i64 = 0;
    var i: i64 = 0;
    while (i < n) : (i += 1) {
        seed = seed *% 6364136223846793005 +% 1442695040888963407;
        const x = @as(f64, @floatFromInt(seed & 0xFFFF)) / 65535.0;
        seed = seed *% 6364136223846793005 +% 1442695040888963407;
        const y = @as(f64, @floatFromInt(seed & 0xFFFF)) / 65535.0;
        if (x*x + y*y <= 1.0) in_circle += 1;
    }
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, InCircle: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, in_circle});
}
