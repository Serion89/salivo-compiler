
const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const n: i64 = 500000; var total: i64 = 0;
    var timer = try std.time.Timer.start();
    var i: i64 = 0;
    while (i < n) : (i += 1) {
        var h = 5381 +% i;
        var j: usize = 0;
        while (j < 50) : (j += 1) h = (h << 5) +% h +% 65;
        total ^= h;
    }
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Hash: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, total});
}
