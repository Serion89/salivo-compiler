const std = @import("std");

fn computeMandelbrot(width: usize, height: usize, max_iter: usize) i64 {
    var total_escaped: i64 = 0;
    var y: usize = 0;
    while (y < height) : (y += 1) {
        const ci: f64 = (@as(f64, @floatFromInt(y)) * 2.0 / @as(f64, @floatFromInt(height))) - 1.0;
        var x: usize = 0;
        while (x < width) : (x += 1) {
            const cr: f64 = (@as(f64, @floatFromInt(x)) * 3.0 / @as(f64, @floatFromInt(width))) - 2.0;
            var zr: f64 = 0.0;
            var zi: f64 = 0.0;
            var iter: usize = 0;
            var escaped: bool = false;
            while (iter < max_iter and !escaped) {
                const zr2: f64 = zr * zr;
                const zi2: f64 = zi * zi;
                if (zr2 + zi2 > 4.0) {
                    escaped = true;
                } else {
                    zi = 2.0 * zr * zi + ci;
                    zr = zr2 - zi2 + cr;
                    iter += 1;
                }
            }
            if (escaped) {
                total_escaped += 1;
            }
        }
    }
    return total_escaped;
}

pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const w: usize = 1500;
    const h: usize = 1500;
    const max_iter: usize = 500;
    const escaped = computeMandelbrot(w, h, max_iter);
    try stdout.print("Mandelbrot Complete: escaped={d}\n", .{escaped});
}
