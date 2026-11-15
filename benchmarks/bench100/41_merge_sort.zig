
const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const n: usize = 100000;
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    const alloc = gpa.allocator();
    const a = try alloc.alloc(i64, n); defer alloc.free(a);
    const b = try alloc.alloc(i64, n); defer alloc.free(b);
    for (0..n) |i| { a[i] = @as(i64, @intCast(i)) *% 2654435761 & 0xFFFFFF; }
    var timer = try std.time.Timer.start();
    var width: usize = 1;
    while (width < n) : (width <<= 1) {
        var i: usize = 0;
        while (i < n) : (i += 2 * width) {
            const left = i;
            const mid = @min(i + width, n);
            const right = @min(i + 2 * width, n);
            var l = left; var r = mid; var k = left;
            while (l < mid and r < right) {
                if (a[l] <= a[r]) { b[k] = a[l]; l += 1; }
                else { b[k] = a[r]; r += 1; }
                k += 1;
            }
            while (l < mid) : ({ l += 1; k += 1; }) b[k] = a[l];
            while (r < right) : ({ r += 1; k += 1; }) b[k] = a[r];
        }
        @memcpy(a, b);
    }
    const checksum = a[0] + a[n/2] + a[n-1];
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Checksum: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, checksum});
}
