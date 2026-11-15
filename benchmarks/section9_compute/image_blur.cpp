#include <iostream>
#include <vector>
#include <cstdint>

static int64_t run_image_blur(int w, int h) {
    int count = w * h;
    std::vector<int64_t> src(count);
    std::vector<int64_t> dst(count);

    for (int y = 0; y < h; y++) {
        for (int x = 0; x < w; x++) {
            src[y * w + x] = (int64_t)((y * 33 + x * 19) % 256);
        }
    }

    for (int y = 1; y < h - 1; y++) {
        for (int x = 1; x < w - 1; x++) {
            int64_t sum = 0;
            for (int dy = -1; dy <= 1; dy++) {
                for (int dx = -1; dx <= 1; dx++) {
                    sum += src[(y + dy) * w + (x + dx)];
                }
            }
            dst[y * w + x] = sum / 9;
        }
    }

    int64_t checksum = 0;
    for (int y = 1; y < h - 1; y++) {
        for (int x = 1; x < w - 1; x++) {
            checksum += dst[y * w + x];
        }
    }

    return checksum;
}

int main() {
    int w = 1024;
    int h = 1024;
    int64_t chk = run_image_blur(w, h);
    std::cout << "Image Blur Complete: checksum=" << chk << "\n";
    return 0;
}
