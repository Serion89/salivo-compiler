
const std = @import("std");
const DIM: usize = 512;
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    const alloc = gpa.allocator();
    const m = try alloc.alloc(i64, DIM * DIM); defer alloc.free(m);
    for (0..DIM) |i| {
        for (0..DIM) |j| { m[i * DIM + j] = @as(i64, @intCast(i * DIM + j)); }
    }
    var timer = try std.time.Timer.start();
    for (0..10) |_| {
        for (0..DIM) |i| {
            var j = i + 1;
            while (j < DIM) : (j += 1) {
                std.mem.swap(i64, &m[i * DIM + j], &m[j * DIM + i]);
            }
        }
    }
    var trace: i64 = 0;
    for (0..DIM) |i| { trace += m[i * DIM + i]; }
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Trace: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, trace});
}
