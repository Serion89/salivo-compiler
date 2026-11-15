const std = @import("std");
pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const N: usize = 512;
    const alloc = std.heap.page_allocator;
    const A = try alloc.alloc(f64, N*N); defer alloc.free(A);
    const B = try alloc.alloc(f64, N*N); defer alloc.free(B);
    const C = try alloc.alloc(f64, N*N); defer alloc.free(C);
    for (0..N*N) |i| { A[i] = @as(f64, @floatFromInt(i % 100)) * 0.01; B[i] = @as(f64, @floatFromInt((i+37) % 100)) * 0.01; C[i] = 0; }
    var timer = try std.time.Timer.start();
    for (0..N) |i| { for (0..N) |k| { const a = A[i*N+k]; for (0..N) |j| { C[i*N+j] += a * B[k*N+j]; } } }
    var checksum: f64 = 0; for (C) |v| { checksum += v; }
    const ns = timer.read();
    const ms_f: f64 = @as(f64, @floatFromInt(ns)) / 1_000_000.0;
    try stdout.print("[RESULT] Compute: {d:.2} ms, Checksum: {d:.4}\n", .{ms_f, checksum});
}
