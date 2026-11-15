using System;
using System.Runtime.InteropServices;

class Program {
    static unsafe long CountPrimesSieve(int n) {
        long* ptr = (long*)Marshal.AllocHGlobal(n * sizeof(long));
        for (int i = 0; i < n; i++) {
            ptr[i] = 1;
        }
        ptr[0] = 0;
        ptr[1] = 0;

        for (long p = 2; p * p < n; p++) {
            if (ptr[p] == 1) {
                for (long mult = p * p; mult < n; mult += p) {
                    ptr[mult] = 0;
                }
            }
        }

        long count = 0;
        for (int j = 2; j < n; j++) {
            if (ptr[j] == 1) {
                count++;
            }
        }

        Marshal.FreeHGlobal((IntPtr)ptr);
        return count;
    }

    static void Main() {
        int limit = 10000000;
        long total = CountPrimesSieve(limit);
        Console.WriteLine($"Prime Sieve Complete: count={total}");
    }
}
