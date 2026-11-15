#include <iostream>
#include <vector>
#include <cstdint>

struct Channel {
    std::vector<int64_t> buffer;
    int head{0};
    int tail{0};
    int size{0};
    int capacity{0};

    explicit Channel(int cap) : buffer(cap), capacity(cap) {}

    inline void send(int64_t val) {
        buffer[tail] = val;
        tail = (tail + 1) % capacity;
        size++;
    }

    inline int64_t recv() {
        int64_t val = buffer[head];
        head = (head + 1) % capacity;
        size--;
        return val;
    }
};

static int64_t run_channel_bench(int count) {
    Channel ch(256);
    int batch = 200;
    int64_t sum = 0;
    int i = 0;
    while (i < count) {
        int b = 0;
        while (b < batch && (i + b) < count) {
            ch.send((int64_t)(i + b + 1));
            b++;
        }
        b = 0;
        while (b < batch && (i + b) < count) {
            int64_t val = ch.recv();
            sum += (val % 1000);
            b++;
        }
        i += batch;
    }
    return sum;
}

int main() {
    int count = 200000;
    int64_t res = run_channel_bench(count);
    std::cout << "Channel Stream Complete: sum=" << res << "\n";
    return 0;
}
