
const std = @import("std");
const PAIRS: usize = 1000;
const LEN: usize = 32;
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    var s1: [LEN]u8 = undefined;
    var s2: [LEN]u8 = undefined;
    var dp: [LEN + 1][LEN + 1]i32 = undefined;
    var timer = try std.time.Timer.start();
    var total_dist: i64 = 0;
    for (0..PAIRS) |p| {
        for (0..LEN) |i| {
            s1[i] = 'A' + @as(u8, @intCast((p * 7 + i * 13) % 26));
            s2[i] = 'A' + @as(u8, @intCast((p * 11 + i * 17) % 26));
        }
        for (0..LEN+1) |i| dp[i][0] = @as(i32, @intCast(i));
        for (0..LEN+1) |j| dp[0][j] = @as(i32, @intCast(j));
        for (1..LEN+1) |i| {
            for (1..LEN+1) |j| {
                const cost: i32 = if (s1[i-1] == s2[j-1]) 0 else 1;
                const del = dp[i-1][j] + 1;
                const ins = dp[i][j-1] + 1;
                const sub = dp[i-1][j-1] + cost;
                dp[i][j] = @min(@min(del, ins), sub);
            }
        }
        total_dist += dp[LEN][LEN];
    }
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, TotalDist: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, total_dist});
}
