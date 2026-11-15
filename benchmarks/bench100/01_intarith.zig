
const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const n: i64 = 10000000;
    var timer = try std.time.Timer.start();
    var sum: i64 = 0;
    var i: i64 = 0;
    while (i < n) : (i += 1) { sum +%= (i *% i +% i *% 7 -% @divTrunc(i, 3)); }
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Checksum: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, sum});
}
