
const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const limit = 10000000;
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    const alloc = gpa.allocator();
    const prime = try alloc.alloc(u8, limit + 1);
    defer alloc.free(prime);
    var timer = try std.time.Timer.start();
    @memset(prime, 1);
    prime[0] = 0; prime[1] = 0;
    var p: usize = 2;
    while (p * p <= limit) : (p += 1) {
        if (prime[p] == 1) {
            var m = p * p;
            while (m <= limit) : (m += p) prime[m] = 0;
        }
    }
    var count: usize = 0;
    for (prime) |v| if (v == 1) { count += 1; };
    const ns = timer.read();
    try stdout.print("[RESULT] Compute: {d}.{d:0>2} ms, Primes: {d}\n", .{ns / 1_000_000, (ns % 1_000_000) / 10_000, count});
}
