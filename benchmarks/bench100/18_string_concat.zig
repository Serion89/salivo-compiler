const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const n: usize = 100000;
    var timer = try std.time.Timer.start();
    var list = std.ArrayList(u8).init(std.heap.page_allocator);
    defer list.deinit();
    try list.ensureTotalCapacity(n * 12);
    var buf: [32]u8 = undefined;
    for (0..n) |i| {
        const s = std.fmt.bufPrint(&buf, "item_{d},", .{i}) catch "";
        try list.appendSlice(s);
    }
    var commas: usize = 0;
    for (list.items) |c| { if (c == ',') commas += 1; }
    const ns = timer.read();
    const ms_f: f64 = @as(f64, @floatFromInt(ns)) / 1_000_000.0;
    try stdout.print("[RESULT] Compute: {d:.2} ms, Length: {d}, Commas: {d}\n", .{ms_f, list.items.len, commas});
}
