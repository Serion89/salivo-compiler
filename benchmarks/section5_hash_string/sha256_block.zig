const std = @import("std");
const Sha256 = std.crypto.hash.sha2.Sha256;

fn runShaBench(iters: usize) !i64 {
    var checksum: i64 = 0;
    var buf: [128]u8 = undefined;
    var hex_buf: [64]u8 = undefined;
    var i: usize = 0;

    while (i < iters) : (i += 1) {
        const msg = try std.fmt.bufPrint(&buf, "transaction_id_{d}_amount_9999_status_verified", .{i});
        var digest: [Sha256.digest_length]u8 = undefined;
        Sha256.hash(msg, &digest, .{});
        _ = try std.fmt.bufPrint(&hex_buf, "{s}", .{std.fmt.fmtSliceHexLower(&digest)});
        const first_char: i64 = hex_buf[0];
        const last_char: i64 = hex_buf[63];
        checksum += first_char + last_char;
    }
    return checksum;
}

pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const iters: usize = 25000;
    const res = try runShaBench(iters);
    try stdout.print("SHA256 Complete: checksum={d}\n", .{res});
}
