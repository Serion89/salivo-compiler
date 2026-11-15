const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const n: usize = 10000;
    const tmpl = "{\"name\":\"user\",\"age\":25,\"active\":true,\"score\":99.5,\"tags\":[\"a\",\"b\",\"c\"]}";
    var timer = try std.time.Timer.start();
    var total_keys: usize = 0;
    for (0..n) |_| {
        var depth: usize = 0; var keys: usize = 0;
        for (tmpl, 0..) |c, i| { if (c=='{') { depth+=1; } else if (c=='}') { depth-=1; } else if (c=='"' and i>0 and tmpl[i-1]!=':' and depth>0) { keys+=1; } }
        total_keys += keys;
    }
    const ns = timer.read();
    const ms_f: f64 = @as(f64, @floatFromInt(ns)) / 1_000_000.0;
    try stdout.print("[RESULT] Compute: {d:.2} ms, Parses: {d}, TotalKeys: {d}\n", .{ms_f, n, total_keys});
}
