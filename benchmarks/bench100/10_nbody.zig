
const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const steps: usize = 500000; const dt: f64 = 0.01;
    var timer = try std.time.Timer.start();
    var x: f64 = 0.0; var y: f64 = 1.0; var vx: f64 = 0.5; var vy: f64 = 0.0;
    var i: usize = 0;
    while (i < steps) : (i += 1) {
        const r2 = x*x + y*y + 0.1;
        const f = -1.0 / (r2 * r2);
        vx += f * x * dt; vy += f * y * dt;
        x += vx * dt; y += vy * dt;
    }
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Pos: {d:.6}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, x});
}
