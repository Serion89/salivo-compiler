
const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const n: i64 = 500000;
    // Target >= 50 ms (~0.02 ms/rep)
    const reps: u64 = 3000;
    var timer = try std.time.Timer.start();
    var base: i64 = 0;
    var prev: i64 = 0;
    var bad = false;
    var rep: u64 = 0;
    while (rep < reps) : (rep += 1) {
        // Anti-fold: carry runtime (prev - base == 0) into seed outside hot loop
        const h0: i64 = 5381 +% (prev -% base);
        var cur: i64 = 0;
        var i: i64 = 0;
        while (i < n) : (i += 1) {
            var h = h0 +% i;
            var j: usize = 0;
            while (j < 50) : (j += 1) h = (h << 5) +% h +% 65;
            cur ^= h;
        }
        if (rep == 0) { base = cur; } else if (cur != base) { bad = true; }
        prev = cur;
    }
    const total: i64 = if (bad) -1 else base;
    const ns = timer.read();
    const avg_ns = ns / reps;
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Hash: {d}, ns: {d}, reps: {d}\n", .{avg_ns / 1_000_000, (avg_ns % 1_000_000) / 10_000, total, ns, reps});
}
