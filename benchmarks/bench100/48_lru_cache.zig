
const std = @import("std");
const CAP: usize = 256;
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const ops: usize = 100000;
    var keys: [CAP]i32 = undefined;
    var vals: [CAP]i32 = undefined;
    var size: usize = 0;
    var timer = try std.time.Timer.start();
    var hits: i64 = 0; var misses: i64 = 0;
    for (0..ops) |i| {
        const key: i32 = @as(i32, @intCast((i * 37 + (i / 10) * 13) % 500));
        var found: ?usize = null;
        for (0..size) |k| {
            if (keys[k] == key) { found = k; break; }
        }
        if (found) |idx| {
            hits += 1;
            const k_val = keys[idx]; const v_val = vals[idx];
            var k = idx;
            while (k > 0) : (k -= 1) { keys[k] = keys[k-1]; vals[k] = vals[k-1]; }
            keys[0] = k_val; vals[0] = v_val;
        } else {
            misses += 1;
            if (size < CAP) size += 1;
            var k = size - 1;
            while (k > 0) : (k -= 1) { keys[k] = keys[k-1]; vals[k] = vals[k-1]; }
            keys[0] = key; vals[0] = @as(i32, @intCast(i));
        }
    }
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Hits: {d}, Misses: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, hits, misses});
}
