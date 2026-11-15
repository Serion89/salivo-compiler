
const std = @import("std");
const N: usize = 16384;
const PI: f64 = 3.14159265358979323846;
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    const alloc = gpa.allocator();
    const rex = try alloc.alloc(f64, N); defer alloc.free(rex);
    const imx = try alloc.alloc(f64, N); defer alloc.free(imx);
    for (0..N) |i| {
        rex[i] = @cos(@as(f64, @floatFromInt(i)) * 0.1);
        imx[i] = @sin(@as(f64, @floatFromInt(i)) * 0.1);
    }
    var timer = try std.time.Timer.start();
    var j: usize = 0;
    for (0..N-1) |i| {
        if (i < j) {
            std.mem.swap(f64, &rex[i], &rex[j]);
            std.mem.swap(f64, &imx[i], &imx[j]);
        }
        var k: usize = N >> 1;
        while (k <= j) : (k >>= 1) { j -= k; }
        j += k;
    }
    var len: usize = 2;
    while (len <= N) : (len <<= 1) {
        const ang = -2.0 * PI / @as(f64, @floatFromInt(len));
        const wlen_r = @cos(ang); const wlen_i = @sin(ang);
        var i: usize = 0;
        while (i < N) : (i += len) {
            var w_r: f64 = 1.0; var w_i: f64 = 0.0;
            for (0..len/2) |k| {
                const u_r = rex[i + k]; const u_i = imx[i + k];
                const v_r = rex[i + k + len/2] * w_r - imx[i + k + len/2] * w_i;
                const v_i = rex[i + k + len/2] * w_i + imx[i + k + len/2] * w_r;
                rex[i + k] = u_r + v_r; imx[i + k] = u_i + v_i;
                rex[i + k + len/2] = u_r - v_r; imx[i + k + len/2] = u_i - v_i;
                const nw_r = w_r * wlen_r - w_i * wlen_i;
                w_i = w_r * wlen_i + w_i * wlen_r;
                w_r = nw_r;
            }
        }
    }
    var norm: f64 = 0.0;
    for (0..N) |i| { norm += rex[i]*rex[i] + imx[i]*imx[i]; }
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Norm: {d:.2}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, norm});
}
