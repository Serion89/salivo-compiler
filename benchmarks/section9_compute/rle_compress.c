#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>

static int64_t run_rle_bench(int count) {
    int64_t* raw = (int64_t*)malloc(sizeof(int64_t) * count);
    int64_t* comp = (int64_t*)malloc(sizeof(int64_t) * count * 2);
    int64_t* decomp = (int64_t*)malloc(sizeof(int64_t) * count);

    int i = 0;
    int64_t val = 65;
    while (i < count) {
        int run_len = (i * 7 + 13) % 40 + 1;
        for (int k = 0; k < run_len && (i + k) < count; k++) {
            raw[i + k] = val;
        }
        val = (val + 1) % 256;
        i += run_len;
    }

    int in_pos = 0;
    int out_pos = 0;
    while (in_pos < count) {
        int64_t cur = raw[in_pos];
        int run = 1;
        while ((in_pos + run) < count && raw[in_pos + run] == cur && run < 255) {
            run++;
        }
        comp[out_pos] = run;
        comp[out_pos + 1] = cur;
        out_pos += 2;
        in_pos += run;
    }

    int d_in = 0;
    int d_out = 0;
    while (d_in < out_pos) {
        int64_t rlen = comp[d_in];
        int64_t bval = comp[d_in + 1];
        for (int j = 0; j < rlen; j++) {
            decomp[d_out + j] = bval;
        }
        d_out += rlen;
        d_in += 2;
    }

    int64_t checksum = 0;
    for (int v = 0; v < count; v++) {
        if (raw[v] == decomp[v]) {
            checksum += (decomp[v] % 100);
        }
    }

    free(raw);
    free(comp);
    free(decomp);
    return checksum;
}

int main() {
    int count = 500000;
    int64_t chk = run_rle_bench(count);
    printf("RLE Compress Complete: checksum=%lld\n", (long long)chk);
    return 0;
}
