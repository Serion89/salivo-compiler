const std = @import("std");

fn partition(arr: []i64, low: usize, high: usize) usize {
    const pivot = arr[high];
    var i: isize = @as(isize, @intCast(low)) - 1;
    var j: usize = low;
    while (j < high) : (j += 1) {
        if (arr[j] <= pivot) {
            i += 1;
            const ui: usize = @intCast(i);
            const temp = arr[ui];
            arr[ui] = arr[j];
            arr[j] = temp;
        }
    }
    const ui: usize = @intCast(i + 1);
    const temp2 = arr[ui];
    arr[ui] = arr[high];
    arr[high] = temp2;
    return ui;
}

fn quickSort(arr: []i64, low: usize, high: usize) void {
    if (low < high) {
        const pi = partition(arr, low, high);
        if (pi > 0) {
            quickSort(arr, low, pi - 1);
        }
        quickSort(arr, pi + 1, high);
    }
}

pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    var gpa = std.heap.GeneralPurposeAllocator(.{}){};
    defer _ = gpa.deinit();
    const allocator = gpa.allocator();

    const n: usize = 1000000;
    const arr = try allocator.alloc(i64, n);
    defer allocator.free(arr);

    var seed: i64 = 123456789;
    var i: usize = 0;
    while (i < n) : (i += 1) {
        seed = @mod((seed * 1103515245 + 12345), 2147483648);
        if (seed < 0) seed = -seed;
        arr[i] = seed;
    }

    quickSort(arr, 0, n - 1);

    const first = arr[0];
    const mid = arr[n / 2];
    const last = arr[n - 1];
    const checksum = @mod((first + mid + last), 1000000);

    try stdout.print("QuickSort Complete: checksum={d}\n", .{checksum});
}
