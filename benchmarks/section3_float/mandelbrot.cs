using System;

class Program {
    static int ComputeMandelbrot(int width, int height, int maxIter) {
        int totalEscaped = 0;
        for (int y = 0; y < height; y++) {
            double ci = (y * 2.0 / height) - 1.0;
            for (int x = 0; x < width; x++) {
                double cr = (x * 3.0 / width) - 2.0;
                double zr = 0.0;
                double zi = 0.0;
                int iter = 0;
                bool escaped = false;
                while (iter < maxIter && !escaped) {
                    double zr2 = zr * zr;
                    double zi2 = zi * zi;
                    if (zr2 + zi2 > 4.0) {
                        escaped = true;
                    } else {
                        zi = 2.0 * zr * zi + ci;
                        zr = zr2 - zi2 + cr;
                        iter++;
                    }
                }
                if (escaped) {
                    totalEscaped++;
                }
            }
        }
        return totalEscaped;
    }

    static void Main() {
        int w = 1500;
        int h = 1500;
        int maxIter = 500;
        int escaped = ComputeMandelbrot(w, h, maxIter);
        Console.WriteLine($"Mandelbrot Complete: escaped={escaped}");
    }
}
