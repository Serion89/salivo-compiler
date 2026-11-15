const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const count: usize = 10000;
    var timer = try std.time.Timer.start();
    var hash: [32]u8 = undefined;
    for (0..count) |_| {
        var h = std.crypto.hash.sha2.Sha256.init(.{});
        h.update("The quick brown fox jumps over the lazy dog");
        h.final(&hash);
    }
    const ns = timer.read();
    const ms_f: f64 = @as(f64, @floatFromInt(ns)) / 1_000_000.0;
    try stdout.print("[RESULT] Compute: {d:.2} ms, Iterations: {d}\n", .{ms_f, count});
}
