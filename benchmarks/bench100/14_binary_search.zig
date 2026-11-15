
const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const n = 1000000;
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    const alloc = gpa.allocator();
    const a = try alloc.alloc(i64, n);
    defer alloc.free(a);
    for (a, 0..) |*v, i| v.* = @as(i64, @intCast(i)) * 3;
    const queries: usize = 5000000;
    var timer = try std.time.Timer.start();
    var found: usize = 0; var q: usize = 0;
    while (q < queries) : (q += 1) {
        const target = @as(i64, @intCast((q * 7) % (n * 3)));
        var low: usize = 0; var high: usize = n - 1;
        while (low <= high) {
            const mid = (low + high) / 2;
            const val = a[mid];
            if (val == target) { found += 1; break; }
            if (val < target) { low = mid + 1; } else {
                if (mid == 0) break;
                high = mid - 1;
            }
        }
    }
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Found: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, found});
}
