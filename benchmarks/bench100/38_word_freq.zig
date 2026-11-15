
const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const n = 200000;
    const table_cap = 65536;
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    const alloc = gpa.allocator();
    const counts = try alloc.alloc(i64, table_cap); defer alloc.free(counts);
    @memset(counts, 0);
    var timer = try std.time.Timer.start();
    for (0..n) |i| {
        var h: u32 = 5381;
        var val = @as(u32, @truncate(i)) *% 2654435761;
        for (0..6) |_| {
            h = (h << 5) +% h +% (val & 0xFF);
            val >>= 4;
        }
        counts[h & (table_cap - 1)] += 1;
    }
    var non_zero: usize = 0; var total: i64 = 0;
    for (counts) |c| { if (c > 0) { non_zero += 1; total += c; } }
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, NonZero: {d}, Total: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, non_zero, total});
}
