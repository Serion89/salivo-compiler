
const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const w: usize = 1500; const h: usize = 1500; const max_iter: usize = 500;
    var timer = try std.time.Timer.start();
    var count: usize = 0; var y: usize = 0;
    while (y < h) : (y += 1) {
        const ci = (@as(f64, @floatFromInt(y)) * 2.0 / @as(f64, @floatFromInt(h))) - 1.0;
        var x: usize = 0;
        while (x < w) : (x += 1) {
            const cr = (@as(f64, @floatFromInt(x)) * 3.0 / @as(f64, @floatFromInt(w))) - 2.0;
            var zr: f64 = 0.0; var zi: f64 = 0.0; var iter: usize = 0;
            while (iter < max_iter) : (iter += 1) {
                const zr2 = zr*zr; const zi2 = zi*zi;
                if (zr2 + zi2 > 4.0) break;
                zi = 2.0*zr*zi + ci; zr = zr2 - zi2 + cr;
            }
            if (iter == max_iter) count += 1;
        }
    }
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, InSet: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, count});
}
