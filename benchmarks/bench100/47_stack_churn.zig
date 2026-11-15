
const std = @import("std");
const STACK_CAP: usize = 10000;
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const ops: usize = 5000000;
    var stack: [STACK_CAP]i64 = undefined;
    var sp: usize = 0;
    var timer = try std.time.Timer.start();
    var checksum: i64 = 0;
    for (0..ops) |i| {
        if ((i & 3) != 0 and sp < STACK_CAP) {
            stack[sp] = @as(i64, @intCast(i)); sp += 1;
        } else if (sp > 0) {
            sp -= 1; checksum ^= stack[sp];
        }
    }
    while (sp > 0) : (sp -= 1) checksum ^= stack[sp - 1];
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Checksum: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, checksum});
}
