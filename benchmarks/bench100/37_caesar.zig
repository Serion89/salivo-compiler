
const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const len: usize = 20000000;
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    const alloc = gpa.allocator();
    const buf = try alloc.alloc(u8, len); defer alloc.free(buf);
    for (0..len) |i| { buf[i] = @as(u8, @intCast(i & 255)); }
    const key = [_]u8{ 0x5A, 0xA5, 0x3C, 0xC3, 0x0F, 0xF0, 0x69, 0x96 };
    var timer = try std.time.Timer.start();
    for (0..len) |i| { buf[i] ^= key[i & 7]; }
    for (0..len) |i| { buf[i] ^= key[i & 7]; }
    var sum: u64 = 0;
    for (buf) |b| { sum += b; }
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Sum: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, sum});
}
