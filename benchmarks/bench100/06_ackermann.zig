
const std = @import("std");
fn ack(m: i64, n: i64) i64 {
    if (m == 0) return n + 1;
    if (n == 0) return ack(m - 1, 1);
    return ack(m - 1, ack(m, n - 1));
}
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    var timer = try std.time.Timer.start();
    const r = ack(3, 11);
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Ack: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, r});
}
