using System;

class Program {
    static long CollatzLen(long n) {
        long steps = 0;
        long val = n;
        while (val > 1) {
            if (val % 2 == 0) {
                val /= 2;
            } else {
                val = 3 * val + 1;
            }
            steps++;
        }
        return steps;
    }

    static long RunCollatz(long limit) {
        long maxSteps = 0;
        long totalSteps = 0;
        for (long i = 1; i <= limit; i++) {
            long s = CollatzLen(i);
            if (s > maxSteps) {
                maxSteps = s;
            }
            totalSteps += s;
        }
        return totalSteps;
    }

    static void Main() {
        long limit = 3000000;
        long res = RunCollatz(limit);
        Console.WriteLine($"Collatz Complete: total={res}");
    }
}
