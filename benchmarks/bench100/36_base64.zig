
const std = @import("std");
const b64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const len: usize = 2000000;
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    const alloc = gpa.allocator();
    const raw = try alloc.alloc(u8, len); defer alloc.free(raw);
    for (0..len) |i| { raw[i] = @as(u8, @intCast((i * 37 + 13) & 255)); }
    const out_len = ((len + 2) / 3) * 4;
    const encoded = try alloc.alloc(u8, out_len); defer alloc.free(encoded);
    var timer = try std.time.Timer.start();
    var p: usize = 0; var i: usize = 0;
    while (i < len) : (i += 3) {
        const val = (@as(u32, raw[i]) << 16) | (@as(u32, raw[i+1]) << 8) | @as(u32, raw[i+2]);
        encoded[p] = b64[(val >> 18) & 63];
        encoded[p+1] = b64[(val >> 12) & 63];
        encoded[p+2] = b64[(val >> 6) & 63];
        encoded[p+3] = b64[val & 63];
        p += 4;
    }
    var hash: u64 = 0;
    for (encoded) |b| { hash = hash *% 31 +% b; }
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Hash: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, hash});
}
