
const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const n: i64 = 10000000;
    var state: usize = 0;
    var transitions = [_]i64{0} ** 8;
    var timer = try std.time.Timer.start();
    var i: i64 = 0;
    while (i < n) : (i += 1) {
        const event = (i ^ (i >> 3)) & 3;
        transitions[state] += 1;
        state = switch (state) {
            0 => if (event == 0) 1 else 2,
            1 => if (event == 1) 3 else 0,
            2 => if (event == 2) 4 else 1,
            3 => if (event == 3) 5 else 2,
            4 => if (event == 0) 6 else 3,
            5 => if (event == 1) 7 else 4,
            6 => if (event == 2) 0 else 5,
            7 => if (event == 3) 2 else 6,
            else => 0,
        };
    }
    var checksum: i64 = 0;
    for (transitions) |t| { checksum = checksum *% 37 +% t; }
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, State: {d}, Checksum: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, state, checksum});
}
