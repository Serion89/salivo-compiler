const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const sz: usize = 1024*1024;
    const alloc = std.heap.page_allocator;
    const data = try alloc.alloc(u8, sz); defer alloc.free(data);
    for (data, 0..) |*b, i| { b.* = if (i % 5 < 3) 'A' else @as(u8, @intCast('A' + (i % 26))); }
    var timer = try std.time.Timer.start();
    var enc = std.ArrayList(u8).init(alloc); defer enc.deinit();
    var i: usize = 0;
    while (i < sz) { const ch = data[i]; var run: usize = 1; while (i+run < sz and data[i+run]==ch and run < 255) { run += 1; } try enc.append(ch); try enc.append(@intCast(run)); i += run; }
    const dec = try alloc.alloc(u8, sz); defer alloc.free(dec);
    var dp: usize = 0;
    var ei: usize = 0;
    while (ei < enc.items.len) : (ei += 2) { var j: usize = 0; while (j < enc.items[ei+1]) : (j += 1) { dec[dp] = enc.items[ei]; dp += 1; } }
    const ok = std.mem.eql(u8, data, dec);
    const ns = timer.read();
    const ms_f: f64 = @as(f64, @floatFromInt(ns)) / 1_000_000.0;
    try stdout.print("[RESULT] Compute: {d:.2} ms, Original: {d}, Encoded: {d}, Match: {}\n", .{ms_f, sz, enc.items.len, ok});
}
