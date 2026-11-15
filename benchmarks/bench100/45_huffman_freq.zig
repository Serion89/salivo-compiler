
const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const len: usize = 10000000;
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    const alloc = gpa.allocator();
    const buf = try alloc.alloc(u8, len); defer alloc.free(buf);
    for (0..len) |i| { buf[i] = @as(u8, @intCast((i * 37 + i / 100) & 255)); }
    var freq = [_]i64{0} ** 256;
    var timer = try std.time.Timer.start();
    for (buf) |b| { freq[b] += 1; }
    var checksum: i64 = 0;
    for (freq) |f| { checksum = checksum *% 33 +% f; }
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Checksum: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, checksum});
}
