
const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const n: i64 = 10000000;
    var sum: f64 = 0.0; var c: f64 = 0.0;
    var timer = try std.time.Timer.start();
    var i: i64 = 1;
    while (i <= n) : (i += 1) {
        var x: f64 = 1.0 / @as(f64, @floatFromInt(i & 1023));
        if ((i & 1023) == 0) x = 0.001;
        const y = x - c;
        const t = sum + y;
        c = (t - sum) - y;
        sum = t;
    }
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Sum: {d:.6}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, sum});
}
