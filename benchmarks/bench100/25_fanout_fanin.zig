
const std = @import("std");
fn work(id: i64) i64 {
    var res = id; var k: i64 = 0;
    while (k < 50000) : (k += 1) res = (res*33 +% k) & 2147483647;
    return res;
}
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const workers: usize = 500;
    var timer = try std.time.Timer.start();
    var total: i64 = 0; var i: usize = 0;
    while (i < workers) : (i += 1) total ^= work(@as(i64, @intCast(i)));
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Hash: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, total});
}
