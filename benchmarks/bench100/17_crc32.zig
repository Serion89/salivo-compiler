
const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const size = 10000000;
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    const alloc = gpa.allocator();
    const b = try alloc.alloc(u8, size);
    defer alloc.free(b);
    for (b, 0..) |*v, i| v.* = @as(u8, @truncate(i & 255));
    var timer = try std.time.Timer.start();
    var crc: u32 = 0xFFFFFFFF;
    for (b) |x| {
        crc ^= @as(u32, x);
        var k: usize = 0;
        while (k < 8) : (k += 1) {
            crc = if ((crc & 1) != 0) ((crc >> 1) ^ 0xEDB88320) else (crc >> 1);
        }
    }
    crc = ~crc;
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, CRC: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, crc});
}
