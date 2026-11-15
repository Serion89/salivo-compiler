
const std = @import("std");
fn tak(x: i64, y: i64, z: i64) i64 {
    if (y < x) return tak(tak(x - 1, y, z), tak(y - 1, z, x), tak(z - 1, x, y));
    return z;
}
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    var timer = try std.time.Timer.start();
    var sum: i64 = 0; var i: usize = 0;
    while (i < 500) : (i += 1) sum += tak(18, 12, 6);
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Checksum: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, sum});
}
