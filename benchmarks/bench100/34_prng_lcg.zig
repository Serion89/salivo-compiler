
const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const n: usize = 50000000;
    var state: u64 = 0x853c49e6748fea9b;
    var timer = try std.time.Timer.start();
    var xor_sum: u64 = 0;
    for (0..n) |_| {
        state = state *% 6364136223846793005 +% 1442695040888963407;
        xor_sum ^= state;
    }
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Xor: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, xor_sum});
}
