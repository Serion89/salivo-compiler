#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>

typedef struct {
    int64_t id;
    int64_t balance;
    int64_t status;
} Record;

static int64_t run_db_bench(int count) {
    Record* table = (Record*)malloc(sizeof(Record) * count);

    for (int i = 0; i < count; i++) {
        table[i].id = i;
        table[i].balance = (i * 31 + 7) % 10000;
        table[i].status = i % 3;
    }

    int64_t checksum = 0;

    for (int q = 0; q < count; q++) {
        int key = (q * 7919) % count;
        checksum += table[key].balance;
    }

    for (int scan = 0; scan < 100; scan++) {
        int start_id = (scan * 887) % (count - 500);
        int end_id = start_id + 500;
        for (int r = start_id; r < end_id; r++) {
            if (table[r].status == 1) {
                checksum += table[r].balance;
            }
        }
    }

    free(table);
    return checksum;
}

int main() {
    int count = 100000;
    int64_t res = run_db_bench(count);
    printf("DB Workload Complete: checksum=%lld\n", (long long)res);
    return 0;
}
