
const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const n = 1000000;
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    const alloc = gpa.allocator();
    const vx = try alloc.alloc(f64, n); defer alloc.free(vx);
    const vy = try alloc.alloc(f64, n); defer alloc.free(vy);
    const vz = try alloc.alloc(f64, n); defer alloc.free(vz);
    for (0..n) |i| {
        vx[i] = @as(f64, @floatFromInt(i & 127)) + 1.0;
        vy[i] = @as(f64, @floatFromInt((i * 3) & 127)) + 1.0;
        vz[i] = @as(f64, @floatFromInt((i * 7) & 127)) + 1.0;
    }
    var timer = try std.time.Timer.start();
    var sum_len: f64 = 0.0;
    for (0..n) |i| {
        const d2 = vx[i]*vx[i] + vy[i]*vy[i] + vz[i]*vz[i];
        const inv_len = 1.0 / @sqrt(d2);
        vx[i] *= inv_len; vy[i] *= inv_len; vz[i] *= inv_len;
        sum_len += vx[i] + vy[i] + vz[i];
    }
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Sum: {d:.2}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, sum_len});
}
