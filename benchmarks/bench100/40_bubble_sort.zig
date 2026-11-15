
const std = @import("std");
const ARRAYS: usize = 2000;
const LEN: usize = 200;
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    var arr: [LEN]i32 = undefined;
    var timer = try std.time.Timer.start();
    var checksum: i64 = 0;
    for (0..ARRAYS) |a| {
        for (0..LEN) |i| { arr[i] = @as(i32, @intCast((a * 1000 + i * 37 + 13) % 9973)); }
        for (0..LEN-1) |i| {
            var swapped = false;
            for (0..LEN-i-1) |j| {
                if (arr[j] > arr[j+1]) {
                    std.mem.swap(i32, &arr[j], &arr[j+1]);
                    swapped = true;
                }
            }
            if (!swapped) break;
        }
        checksum += arr[0] + arr[LEN-1];
    }
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Checksum: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, checksum});
}
