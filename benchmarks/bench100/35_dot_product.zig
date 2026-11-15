
const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const n = 10000000;
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    const alloc = gpa.allocator();
    const a = try alloc.alloc(f64, n); defer alloc.free(a);
    const b = try alloc.alloc(f64, n); defer alloc.free(b);
    for (0..n) |i| {
        a[i] = @as(f64, @floatFromInt(i & 127)) * 0.125;
        b[i] = @as(f64, @floatFromInt((i + 3) & 127)) * 0.0625;
    }
    var timer = try std.time.Timer.start();
    var dot: f64 = 0.0;
    for (0..n) |i| { dot += a[i] * b[i]; }
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Dot: {d:.2}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, dot});
}
