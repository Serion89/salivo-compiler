using System;
using System.Runtime.InteropServices;

class Program {
    static unsafe int Partition(long* arr, int low, int high) {
        long pivot = arr[high];
        int i = low - 1;
        for (int j = low; j < high; j++) {
            if (arr[j] <= pivot) {
                i++;
                long temp = arr[i];
                arr[i] = arr[j];
                arr[j] = temp;
            }
        }
        long temp2 = arr[i + 1];
        arr[i + 1] = arr[high];
        arr[high] = temp2;
        return i + 1;
    }

    static unsafe void QuickSort(long* arr, int low, int high) {
        if (low < high) {
            int pi = Partition(arr, low, high);
            QuickSort(arr, low, pi - 1);
            QuickSort(arr, pi + 1, high);
        }
    }

    static unsafe void Main() {
        int n = 1000000;
        long* arr = (long*)Marshal.AllocHGlobal(n * sizeof(long));

        long seed = 123456789;
        for (int i = 0; i < n; i++) {
            seed = (seed * 1103515245 + 12345) % 2147483648;
            if (seed < 0) seed = -seed;
            arr[i] = seed;
        }

        QuickSort(arr, 0, n - 1);

        long first = arr[0];
        long mid = arr[n / 2];
        long last = arr[n - 1];
        long checksum = (first + mid + last) % 1000000;

        Marshal.FreeHGlobal((IntPtr)arr);
        Console.WriteLine($"QuickSort Complete: checksum={checksum}");
    }
}
