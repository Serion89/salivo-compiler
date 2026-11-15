
const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const n = 2000000;
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    const alloc = gpa.allocator();
    var v = std.ArrayList(i64).init(alloc);
    defer v.deinit();
    try v.ensureTotalCapacity(16);
    var timer = try std.time.Timer.start();
    var i: usize = 0;
    while (i < n) : (i += 1) try v.append(@as(i64, @intCast(i * 5)));
    var sum: i64 = 0; var j: usize = 0;
    while (j < 1000) : (j += 1) sum += v.items[j * 2000];
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Len: {d}, Sum: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, v.items.len, sum});
}
