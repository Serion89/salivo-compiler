const std = @import("std");

fn runMatmul(allocator: std.mem.Allocator, n: usize) !f64 {
    const count = n * n;
    const a = try allocator.alloc(f64, count);
    defer allocator.free(a);
    const b = try allocator.alloc(f64, count);
    defer allocator.free(b);
    const c = try allocator.alloc(f64, count);
    defer allocator.free(c);

    var i: usize = 0;
    while (i < n) : (i += 1) {
        var j: usize = 0;
        while (j < n) : (j += 1) {
            const idx = i * n + j;
            a[idx] = @as(f64, @floatFromInt((i + j) % 100)) * 0.01;
            b[idx] = @as(f64, @floatFromInt((i * j) % 100)) * 0.01;
            c[idx] = 0.0;
        }
    }

    i = 0;
    while (i < n) : (i += 1) {
        var j: usize = 0;
        while (j < n) : (j += 1) {
            var sum: f64 = 0.0;
            var k: usize = 0;
            while (k < n) : (k += 1) {
                sum += a[i * n + k] * b[k * n + j];
            }
            c[i * n + j] = sum;
        }
    }

    const top_left = c[0];
    const bottom_right = c[(n - 1) * n + (n - 1)];
    return top_left + bottom_right;
}

pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    defer _ = gpa.deinit();
    const allocator = gpa.allocator();

    const n: usize = 300;
    const chk = try runMatmul(allocator, n);
    try stdout.print("Matmul Complete: checksum={d}\n", .{@as(i64, @intFromFloat(chk * 1000.0))});
}
