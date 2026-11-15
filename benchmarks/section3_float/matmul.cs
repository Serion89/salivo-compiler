using System;
using System.Runtime.InteropServices;

class Program {
    static unsafe double RunMatmul(int n) {
        int count = n * n;
        double* a = (double*)Marshal.AllocHGlobal(count * sizeof(double));
        double* b = (double*)Marshal.AllocHGlobal(count * sizeof(double));
        double* c = (double*)Marshal.AllocHGlobal(count * sizeof(double));

        for (int i = 0; i < n; i++) {
            for (int j = 0; j < n; j++) {
                int idx = i * n + j;
                a[idx] = ((i + j) % 100) * 0.01;
                b[idx] = ((i * j) % 100) * 0.01;
                c[idx] = 0.0;
            }
        }

        for (int i = 0; i < n; i++) {
            for (int j = 0; j < n; j++) {
                double sum = 0.0;
                for (int k = 0; k < n; k++) {
                    sum += a[i * n + k] * b[k * n + j];
                }
                c[i * n + j] = sum;
            }
        }

        double topLeft = c[0];
        double bottomRight = c[(n - 1) * n + (n - 1)];
        double checksum = topLeft + bottomRight;

        Marshal.FreeHGlobal((IntPtr)a);
        Marshal.FreeHGlobal((IntPtr)b);
        Marshal.FreeHGlobal((IntPtr)c);

        return checksum;
    }

    static void Main() {
        int n = 300;
        double chk = RunMatmul(n);
        Console.WriteLine($"Matmul Complete: checksum={(long)(chk * 1000.0)}");
    }
}
