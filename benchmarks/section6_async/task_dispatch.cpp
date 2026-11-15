#include <iostream>
#include <vector>
#include <cstdint>

constexpr size_t RUNTIME_CAP = 65536;

struct TaskRuntime {
    int64_t queue[RUNTIME_CAP] = {0};
    size_t head = 0;
    size_t tail = 0;

    inline size_t spawn(int64_t val) {
        size_t tid = tail;
        queue[tail] = val;
        tail = (tail + 1) % RUNTIME_CAP;
        return tid;
    }

    inline int64_t poll() {
        int64_t val = queue[head];
        head = (head + 1) % RUNTIME_CAP;
        return val;
    }
};

#if defined(_MSC_VER)
__declspec(noinline)
#else
__attribute__((noinline))
#endif
int64_t run_tasks(size_t count) {
    TaskRuntime rt;
    int64_t sum = 0;
    for (size_t i = 0; i < count; i++) {
        rt.spawn((int64_t)(i + 1));
        int64_t val = rt.poll();
        sum += val % 100;
    }
    return sum;
}

int main() {
    size_t count = 50000;
    int64_t res = run_tasks(count);
    std::cout << "Task Dispatch Complete: sum=" << res << "\n";
    return 0;
}
