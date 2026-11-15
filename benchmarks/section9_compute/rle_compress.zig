const std = @import("std");

fn runRleBench(allocator: std.mem.Allocator, count: usize) !i64 {
    const raw = try allocator.alloc(i64, count);
    defer allocator.free(raw);
    const comp = try allocator.alloc(i64, count * 2);
    defer allocator.free(comp);
    const decomp = try allocator.alloc(i64, count);
    defer allocator.free(decomp);

    var i: usize = 0;
    var val: i64 = 65;
    while (i < count) {
        const run_len: usize = @intCast(@mod(i * 7 + 13, 40) + 1);
        var k: usize = 0;
        while (k < run_len and (i + k) < count) : (k += 1) {
            raw[i + k] = val;
        }
        val = @mod((val + 1), 256);
        i += run_len;
    }

    var in_pos: usize = 0;
    var out_pos: usize = 0;
    while (in_pos < count) {
        const cur = raw[in_pos];
        var run: usize = 1;
        while ((in_pos + run) < count and raw[in_pos + run] == cur and run < 255) : (run += 1) {}
        comp[out_pos] = @intCast(run);
        comp[out_pos + 1] = cur;
        out_pos += 2;
        in_pos += run;
    }

    var d_in: usize = 0;
    var d_out: usize = 0;
    while (d_in < out_pos) {
        const rlen: usize = @intCast(comp[d_in]);
        const bval = comp[d_in + 1];
        var j: usize = 0;
        while (j < rlen) : (j += 1) {
            decomp[d_out + j] = bval;
        }
        d_out += rlen;
        d_in += 2;
    }

    var checksum: i64 = 0;
    var v: usize = 0;
    while (v < count) : (v += 1) {
        const orig = raw[v];
        const dec = decomp[v];
        if (orig == dec) {
            checksum += @mod(dec, 100);
        }
    }

    return checksum;
}

pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    defer _ = gpa.deinit();
    const allocator = gpa.allocator();

    const count: usize = 500000;
    const chk = try runRleBench(allocator, count);
    try stdout.print("RLE Compress Complete: checksum={d}\n", .{chk});
}
