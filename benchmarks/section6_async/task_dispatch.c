#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>

#define RUNTIME_CAP 65536

typedef struct {
    int64_t queue[RUNTIME_CAP];
    size_t head;
    size_t tail;
} TaskRuntime;

static inline size_t rt_spawn(TaskRuntime *rt, int64_t val) {
    size_t tid = rt->tail;
    rt->queue[rt->tail] = val;
    rt->tail = (rt->tail + 1) % RUNTIME_CAP;
    return tid;
}

static inline int64_t rt_poll(TaskRuntime *rt) {
    int64_t val = rt->queue[rt->head];
    rt->head = (rt->head + 1) % RUNTIME_CAP;
    return val;
}

__declspec(noinline) int64_t run_tasks(size_t count) {
    TaskRuntime rt = {0};
    int64_t sum = 0;
    for (size_t i = 0; i < count; i++) {
        rt_spawn(&rt, (int64_t)(i + 1));
        int64_t val = rt_poll(&rt);
        sum += val % 100;
    }
    return sum;
}

int main() {
    size_t count = 50000;
    int64_t res = run_tasks(count);
    printf("Task Dispatch Complete: sum=%lld\n", (long long)res);
    return 0;
}
