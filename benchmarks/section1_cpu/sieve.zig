const std = @import("std");

fn countPrimesSieve(allocator: std.mem.Allocator, n: usize) !i64 {
    const ptr = try allocator.alloc(i64, n);
    defer allocator.free(ptr);

    for (ptr) |*elem| {
        elem.* = 1;
    }
    ptr[0] = 0;
    ptr[1] = 0;

    var p: usize = 2;
    while (p * p < n) : (p += 1) {
        if (ptr[p] == 1) {
            var mult: usize = p * p;
            while (mult < n) : (mult += p) {
                ptr[mult] = 0;
            }
        }
    }

    var count: i64 = 0;
    var j: usize = 2;
    while (j < n) : (j += 1) {
        if (ptr[j] == 1) {
            count += 1;
        }
    }
    return count;
}

pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    defer _ = gpa.deinit();
    const allocator = gpa.allocator();

    const limit: usize = 10000000;
    const total = try countPrimesSieve(allocator, limit);
    try stdout.print("Prime Sieve Complete: count={d}\n", .{total});
}
