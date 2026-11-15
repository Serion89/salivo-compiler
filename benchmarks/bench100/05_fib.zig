
const std = @import("std");
fn fib(n: i64) i64 { if (n <= 1) return n; return fib(n-1) + fib(n-2); }
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    var timer = try std.time.Timer.start();
    const r = fib(40);
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Fib: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, r});
}
