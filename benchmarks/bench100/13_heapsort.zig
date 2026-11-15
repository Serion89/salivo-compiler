
const std = @import("std");
fn sift(a: []i64, root_in: usize, end: usize) void {
    var root = root_in;
    while (root*2 + 1 <= end) {
        var child = root*2 + 1;
        if (child+1 <= end and a[child] < a[child+1]) child += 1;
        if (a[root] < a[child]) {
            std.mem.swap(i64, &a[root], &a[child]);
            root = child;
        } else break;
    }
}
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const n: usize = 100000;
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    const alloc = gpa.allocator();
    const a = try alloc.alloc(i64, n);
    defer alloc.free(a);
    var seed: i64 = 987654321;
    for (a) |*v| { seed = (seed*1103515245 + 12345) & 2147483647; v.* = seed; }
    var timer = try std.time.Timer.start();
    var s: usize = (n-2)/2;
    while (true) {
        sift(a, s, n-1);
        if (s == 0) break;
        s -= 1;
    }
    var e = n - 1;
    while (e > 0) : (e -= 1) {
        std.mem.swap(i64, &a[0], &a[e]);
        sift(a, 0, e-1);
    }
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Checksum: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, a[0]});
}
