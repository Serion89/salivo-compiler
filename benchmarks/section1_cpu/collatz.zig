const std = @import("std");

fn collatzLen(n: i64) i64 {
    var steps: i64 = 0;
    var val: i64 = n;
    while (val > 1) {
        if (@mod(val, 2) == 0) {
            val = @divTrunc(val, 2);
        } else {
            val = 3 * val + 1;
        }
        steps += 1;
    }
    return steps;
}

fn runCollatz(limit: i64) i64 {
    var max_steps: i64 = 0;
    var total_steps: i64 = 0;
    var i: i64 = 1;
    while (i <= limit) : (i += 1) {
        const s = collatzLen(i);
        if (s > max_steps) {
            max_steps = s;
        }
        total_steps += s;
    }
    return total_steps;
}

pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const limit: i64 = 3000000;
    const res = runCollatz(limit);
    try stdout.print("Collatz Complete: total={d}\n", .{res});
}
