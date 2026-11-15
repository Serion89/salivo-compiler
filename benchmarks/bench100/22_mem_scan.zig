
const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const count = 6250000;
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    const alloc = gpa.allocator();
    const b = try alloc.alloc(i64, count);
    defer alloc.free(b);
    for (b, 0..) |*v, i| v.* = @as(i64, @intCast(i & 255));
    var timer = try std.time.Timer.start();
    var sum: i64 = 0;
    for (b) |v| sum += v;
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Sum: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, sum});
}
