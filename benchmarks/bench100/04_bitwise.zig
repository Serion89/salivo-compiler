
const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const n: i64 = 20000000;
    var x: i64 = 123456789;
    var timer = try std.time.Timer.start();
    var i: i64 = 0;
    while (i < n) : (i += 1) {
        x ^= x << 13; x ^= x >> 17; x ^= x << 5; x +%= i;
    }
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, State: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, x});
}
