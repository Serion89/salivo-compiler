using System;
using System.Runtime.InteropServices;

class Program {
    static unsafe long RunRleBench(int count) {
        long* raw = (long*)Marshal.AllocHGlobal(count * sizeof(long));
        long* comp = (long*)Marshal.AllocHGlobal(count * 2 * sizeof(long));
        long* decomp = (long*)Marshal.AllocHGlobal(count * sizeof(long));

        int i = 0;
        long val = 65;
        while (i < count) {
            int runLen = (i * 7 + 13) % 40 + 1;
            int k = 0;
            while (k < runLen && (i + k) < count) {
                raw[i + k] = val;
                k++;
            }
            val = (val + 1) % 256;
            i += runLen;
        }

        int inPos = 0;
        int outPos = 0;
        while (inPos < count) {
            long cur = raw[inPos];
            int run = 1;
            while ((inPos + run) < count && raw[inPos + run] == cur && run < 255) {
                run++;
            }
            comp[outPos] = run;
            comp[outPos + 1] = cur;
            outPos += 2;
            inPos += run;
        }

        int dIn = 0;
        int dOut = 0;
        while (dIn < outPos) {
            long rlen = comp[dIn];
            long bval = comp[dIn + 1];
            int j = 0;
            while (j < rlen) {
                decomp[dOut + j] = bval;
                j++;
            }
            dOut += (int)rlen;
            dIn += 2;
        }

        long checksum = 0;
        for (int v = 0; v < count; v++) {
            long orig = raw[v];
            long dec = decomp[v];
            if (orig == dec) {
                checksum += (dec % 100);
            }
        }

        Marshal.FreeHGlobal((IntPtr)raw);
        Marshal.FreeHGlobal((IntPtr)comp);
        Marshal.FreeHGlobal((IntPtr)decomp);
        return checksum;
    }

    static void Main() {
        int count = 500000;
        long chk = RunRleBench(count);
        Console.WriteLine($"RLE Compress Complete: checksum={chk}");
    }
}
