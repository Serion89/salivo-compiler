
const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const limit: i64 = 3000000;
    var timer = try std.time.Timer.start();
    var max_steps: i64 = 0; var max_num: i64 = 0;
    var i: i64 = 1;
    while (i <= limit) : (i += 1) {
        var n = i; var steps: i64 = 0;
        while (n != 1) {
            if ((n & 1) == 0) n = @divTrunc(n, 2) else n = 3 *% n +% 1;
            steps += 1;
        }
        if (steps > max_steps) { max_steps = steps; max_num = i; }
    }
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Num: {d}, Steps: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, max_num, max_steps});
}
