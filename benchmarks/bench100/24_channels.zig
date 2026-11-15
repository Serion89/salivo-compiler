const std = @import("std");

const CAP = 1024;
const Channel = struct {
    buf: [CAP]i64 = undefined,
    head: usize = 0,
    tail: usize = 0,
    count: usize = 0,
    done: bool = false,
    mutex: std.Thread.Mutex = .{},
    not_empty: std.Thread.Condition = .{},
    not_full: std.Thread.Condition = .{},

    fn send(self: *Channel, val: i64) void {
        self.mutex.lock();
        defer self.mutex.unlock();
        while (self.count == CAP) {
            self.not_full.wait(&self.mutex);
        }
        self.buf[self.head] = val;
        self.head = (self.head + 1) % CAP;
        self.count += 1;
        self.not_empty.signal();
    }

    fn recv(self: *Channel) ?i64 {
        self.mutex.lock();
        defer self.mutex.unlock();
        while (self.count == 0 and !self.done) {
            self.not_empty.wait(&self.mutex);
        }
        if (self.count == 0 and self.done) return null;
        const val = self.buf[self.tail];
        self.tail = (self.tail + 1) % CAP;
        self.count -= 1;
        self.not_full.signal();
        return val;
    }

    fn close(self: *Channel) void {
        self.mutex.lock();
        defer self.mutex.unlock();
        self.done = true;
        self.not_empty.broadcast();
    }
};

fn producer(ch: *Channel, n: usize) void {
    var i: usize = 0;
    while (i < n) : (i += 1) {
        ch.send(@as(i64, @intCast(i)));
    }
    ch.close();
}

pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    const n: usize = 200000;
    var ch = Channel{};

    var timer = try std.time.Timer.start();
    const t = try std.Thread.spawn(.{}, producer, .{ &ch, n });
    var sum: i64 = 0;
    while (ch.recv()) |val| {
        sum += @mod(val, 1000);
    }
    t.join();
    const ns = timer.read();
    const ms_f: f64 = @as(f64, @floatFromInt(ns)) / 1_000_000.0;
    try stdout.print("[RESULT] Compute: {d:.2} ms, Messages: {d}, Checksum: {d}\n", .{ms_f, n, sum});
}
