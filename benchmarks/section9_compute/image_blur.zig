const std = @import("std");

fn runImageBlur(allocator: std.mem.Allocator, w: usize, h: usize) !i64 {
    const count = w * h;
    const src = try allocator.alloc(i64, count);
    defer allocator.free(src);
    const dst = try allocator.alloc(i64, count);
    defer allocator.free(dst);

    var y: usize = 0;
    while (y < h) : (y += 1) {
        var x: usize = 0;
        while (x < w) : (x += 1) {
            src[y * w + x] = @intCast((y * 33 + x * 19) % 256);
        }
    }

    y = 1;
    while (y < h - 1) : (y += 1) {
        const r0 = (y - 1) * w;
        const r1 = y * w;
        const r2 = (y + 1) * w;
        var x: usize = 1;
        while (x < w - 1) : (x += 1) {
            const x0 = x - 1;
            const x1 = x;
            const x2 = x + 1;
            const sum = src[r0 + x0] + src[r0 + x1] + src[r0 + x2]
                      + src[r1 + x0] + src[r1 + x1] + src[r1 + x2]
                      + src[r2 + x0] + src[r2 + x1] + src[r2 + x2];
            dst[r1 + x1] = @divTrunc(sum, 9);
        }
    }

    var checksum: i64 = 0;
    y = 1;
    while (y < h - 1) : (y += 1) {
        var x: usize = 1;
        while (x < w - 1) : (x += 1) {
            checksum += dst[y * w + x];
        }
    }

    return checksum;
}

pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    defer _ = gpa.deinit();
    const allocator = gpa.allocator();

    const w: usize = 1024;
    const h: usize = 1024;
    const chk = try runImageBlur(allocator, w, h);
    try stdout.print("Image Blur Complete: checksum={d}\n", .{chk});
}
