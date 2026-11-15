#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>

typedef struct {
    int64_t* buffer;
    int head;
    int tail;
    int size;
    int capacity;
} Channel;

static Channel* channel_create(int cap) {
    Channel* ch = (Channel*)malloc(sizeof(Channel));
    ch->buffer = (int64_t*)malloc(sizeof(int64_t) * cap);
    ch->head = 0;
    ch->tail = 0;
    ch->size = 0;
    ch->capacity = cap;
    return ch;
}

static void channel_send(Channel* ch, int64_t val) {
    ch->buffer[ch->tail] = val;
    ch->tail = (ch->tail + 1) % ch->capacity;
    ch->size++;
}

static int64_t channel_recv(Channel* ch) {
    int64_t val = ch->buffer[ch->head];
    ch->head = (ch->head + 1) % ch->capacity;
    ch->size--;
    return val;
}

static int64_t run_channel_bench(int count) {
    Channel* ch = channel_create(256);
    int batch = 200;
    int64_t sum = 0;
    int i = 0;
    while (i < count) {
        int b = 0;
        while (b < batch && (i + b) < count) {
            channel_send(ch, (int64_t)(i + b + 1));
            b++;
        }
        b = 0;
        while (b < batch && (i + b) < count) {
            int64_t val = channel_recv(ch);
            sum += (val % 1000);
            b++;
        }
        i += batch;
    }
    free(ch->buffer);
    free(ch);
    return sum;
}

int main() {
    int count = 200000;
    int64_t res = run_channel_bench(count);
    printf("Channel Stream Complete: sum=%lld\n", (long long)res);
    return 0;
}
