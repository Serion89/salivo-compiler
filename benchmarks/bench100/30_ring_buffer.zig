
const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const cap = 65536; const mask = cap - 1;
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    const alloc = gpa.allocator();
    const ring = try alloc.alloc(i64, cap);
    defer alloc.free(ring);
    const n = 1000000;
    var timer = try std.time.Timer.start();
    var head: usize = 0; var tail: usize = 0; var sum: i64 = 0;
    var i: usize = 0;
    while (i < n) : (i += 1) {
        ring[head & mask] = @as(i64, @intCast(i)); head += 1;
        if (head - tail >= 16) { sum += ring[tail & mask]; tail += 1; }
    }
    while (tail < head) : (tail += 1) sum += ring[tail & mask];
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Checksum: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, sum});
}
