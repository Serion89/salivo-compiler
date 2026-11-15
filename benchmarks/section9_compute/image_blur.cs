using System;
using System.Runtime.InteropServices;

class Program {
    static unsafe long RunImageBlur(int w, int h) {
        int count = w * h;
        long* src = (long*)Marshal.AllocHGlobal(count * sizeof(long));
        long* dst = (long*)Marshal.AllocHGlobal(count * sizeof(long));

        for (int y = 0; y < h; y++) {
            for (int x = 0; x < w; x++) {
                src[y * w + x] = (y * 33 + x * 19) % 256;
            }
        }

        for (int y = 1; y < h - 1; y++) {
            int r0 = (y - 1) * w;
            int r1 = y * w;
            int r2 = (y + 1) * w;
            for (int x = 1; x < w - 1; x++) {
                int x0 = x - 1;
                int x1 = x;
                int x2 = x + 1;
                long sum = src[r0 + x0] + src[r0 + x1] + src[r0 + x2]
                         + src[r1 + x0] + src[r1 + x1] + src[r1 + x2]
                         + src[r2 + x0] + src[r2 + x1] + src[r2 + x2];
                dst[r1 + x1] = sum / 9;
            }
        }

        long checksum = 0;
        for (int y = 1; y < h - 1; y++) {
            for (int x = 1; x < w - 1; x++) {
                checksum += dst[y * w + x];
            }
        }

        Marshal.FreeHGlobal((IntPtr)src);
        Marshal.FreeHGlobal((IntPtr)dst);
        return checksum;
    }

    static void Main() {
        int w = 1024;
        int h = 1024;
        long chk = RunImageBlur(w, h);
        Console.WriteLine($"Image Blur Complete: checksum={chk}");
    }
}
