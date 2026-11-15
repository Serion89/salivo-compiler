
const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const size = 10000000;
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    const alloc = gpa.allocator();
    const b = try alloc.alloc(u8, size);
    defer alloc.free(b);
    for (b, 0..) |*v, i| v.* = @as(u8, @truncate(97 + (i % 26)));
    var timer = try std.time.Timer.start();
    for (b) |*c| { if (c.* >= 'a' and c.* <= 'z') c.* -= 32; }
    var count: usize = 0;
    for (b) |c| if (c == 'A') { count += 1; };
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, CountA: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, count});
}
