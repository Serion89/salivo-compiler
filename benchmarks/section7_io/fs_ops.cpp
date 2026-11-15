#include <iostream>
#include <fstream>
#include <vector>
#include <cstdint>
#include <cstdio>

static int64_t run_fs_bench(const char* path, int records) {
    FILE* f = std::fopen(path, "wb");
    if (!f) return -1;

    for (int rec = 0; rec < records; rec++) {
        for (int b = 0; b < 64; b++) {
            uint8_t val = (uint8_t)((rec * 7 + b * 13) % 256);
            std::fputc(val, f);
        }
    }
    std::fflush(f);
    std::fclose(f);

    FILE* fr = std::fopen(path, "rb");
    if (!fr) return -1;

    int64_t checksum = 0;
    for (int q = 0; q < 1000; q++) {
        int rec_idx = (q * 37) % records;
        std::fseek(fr, (long)(rec_idx * 64), SEEK_SET);
        for (int k = 0; k < 64; k++) {
            int val = std::fgetc(fr);
            if (val != EOF) {
                checksum += val;
            }
        }
    }
    std::fclose(fr);
    return checksum;
}

int main() {
    const char* path = "fs_bench.dat";
    int records = 2000;
    int64_t chk = run_fs_bench(path, records);
    std::cout << "FS Ops Complete: checksum=" << chk << "\n";
    return 0;
}
