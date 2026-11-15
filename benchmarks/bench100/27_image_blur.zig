const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const W: usize = 1024; const H: usize = 1024;
    const alloc = std.heap.page_allocator;
    const src = try alloc.alloc(u8, W*H); defer alloc.free(src);
    const dst = try alloc.alloc(u8, W*H); defer alloc.free(dst);
    for (src, 0..) |*b, i| { b.* = @intCast(i % 256); }
    @memset(dst, 0);
    var timer = try std.time.Timer.start();
    for (1..H-1) |y| { for (1..W-1) |x| {
        var sum: i32 = 0;
        const yi: i32 = @intCast(y); const xi: i32 = @intCast(x);
        var dy: i32 = -1; while (dy <= 1) : (dy += 1) { var dx: i32 = -1; while (dx <= 1) : (dx += 1) {
            sum += @as(i32, src[@intCast((yi+dy)*@as(i32,@intCast(W))+(xi+dx))]);
        } }
        dst[y*W+x] = @intCast(@divTrunc(sum, 9));
    }}
    var check: i64 = 0; for (dst) |b| { check += @as(i64, b); }
    const ns = timer.read();
    const ms_f: f64 = @as(f64, @floatFromInt(ns)) / 1_000_000.0;
    try stdout.print("[RESULT] Compute: {d:.2} ms, Pixels: {d}, Checksum: {d}\n", .{ms_f, W*H, check});
}
