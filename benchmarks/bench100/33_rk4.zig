
const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const steps: usize = 1000000;
    const dt: f64 = 0.001;
    var x: f64 = 1.0; var v: f64 = 0.0;
    const omega2: f64 = 4.0; const gamma_d: f64 = 0.01;
    var timer = try std.time.Timer.start();
    var sum_x: f64 = 0.0;
    for (0..steps) |_| {
        const k1_x = v;
        const k1_v = -omega2 * x - gamma_d * v;
        const x_half = x + 0.5 * dt * k1_x;
        const v_half = v + 0.5 * dt * k1_v;
        const k2_x = v_half;
        const k2_v = -omega2 * x_half - gamma_d * v_half;
        const x_half2 = x + 0.5 * dt * k2_x;
        const v_half2 = v + 0.5 * dt * k2_v;
        const k3_x = v_half2;
        const k3_v = -omega2 * x_half2 - gamma_d * v_half2;
        const x_full = x + dt * k3_x;
        const v_full = v + dt * k3_v;
        const k4_x = v_full;
        const k4_v = -omega2 * x_full - gamma_d * v_full;
        x += (dt / 6.0) * (k1_x + 2.0*k2_x + 2.0*k3_x + k4_x);
        v += (dt / 6.0) * (k1_v + 2.0*k2_v + 2.0*k3_v + k4_v);
        sum_x += x;
    }
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, X: {d:.4}, SumX: {d:.2}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, x, sum_x});
}
