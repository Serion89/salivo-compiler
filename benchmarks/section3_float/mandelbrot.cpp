#include <iostream>
#include <cstdint>

#if defined(_MSC_VER)
__declspec(noinline)
#else
__attribute__((noinline))
#endif
int64_t compute_mandelbrot(int64_t width, int64_t height, int64_t max_iter) {
    int64_t total_escaped = 0;
    for (int64_t y = 0; y < height; y++) {
        double ci = ((double)y * 2.0 / (double)height) - 1.0;
        for (int64_t x = 0; x < width; x++) {
            double cr = ((double)x * 3.0 / (double)width) - 2.0;
            double zr = 0.0;
            double zi = 0.0;
            int64_t iter = 0;
            bool escaped = false;
            while (iter < max_iter && !escaped) {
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
                total_escaped++;
            }
        }
    }
    return total_escaped;
}

int main() {
    int64_t w = 1500;
    int64_t h = 1500;
    int64_t max_iter = 500;
    int64_t escaped = compute_mandelbrot(w, h, max_iter);
    std::cout << "Mandelbrot Complete: escaped=" << escaped << "\n";
    return 0;
}
