#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <windows.h>

static double ms() {
    static LARGE_INTEGER f; static int init=0;
    if(!init){ QueryPerformanceFrequency(&f); init=1; }
    LARGE_INTEGER c; QueryPerformanceCounter(&c);
    return (double)c.QuadPart / (double)f.QuadPart * 1000.0;
}

#define CAP 1024
typedef struct {
    int64_t buf[CAP];
    int head;
    int tail;
    int count;
    CRITICAL_SECTION cs;
    CONDITION_VARIABLE not_empty;
    CONDITION_VARIABLE not_full;
    int done;
} Channel;

static Channel ch;

static void ch_init() {
    ch.head = ch.tail = ch.count = ch.done = 0;
    InitializeCriticalSection(&ch.cs);
    InitializeConditionVariable(&ch.not_empty);
    InitializeConditionVariable(&ch.not_full);
}

static void ch_send(int64_t val) {
    EnterCriticalSection(&ch.cs);
    while (ch.count == CAP) {
        SleepConditionVariableCS(&ch.not_full, &ch.cs, INFINITE);
    }
    ch.buf[ch.head] = val;
    ch.head = (ch.head + 1) % CAP;
    ch.count++;
    WakeConditionVariable(&ch.not_empty);
    LeaveCriticalSection(&ch.cs);
}

static int ch_recv(int64_t* val) {
    EnterCriticalSection(&ch.cs);
    while (ch.count == 0 && !ch.done) {
        SleepConditionVariableCS(&ch.not_empty, &ch.cs, INFINITE);
    }
    if (ch.count == 0 && ch.done) {
        LeaveCriticalSection(&ch.cs);
        return 0;
    }
    *val = ch.buf[ch.tail];
    ch.tail = (ch.tail + 1) % CAP;
    ch.count--;
    WakeConditionVariable(&ch.not_full);
    LeaveCriticalSection(&ch.cs);
    return 1;
}

static DWORD WINAPI producer(LPVOID arg) {
    int n = *(int*)arg;
    for (int i = 0; i < n; i++) {
        ch_send(i);
    }
    EnterCriticalSection(&ch.cs);
    ch.done = 1;
    WakeAllConditionVariable(&ch.not_empty);
    LeaveCriticalSection(&ch.cs);
    return 0;
}

int main() {
    int n = 200000;
    ch_init();
    double t0 = ms();
    HANDLE t = CreateThread(NULL, 0, producer, &n, 0, NULL);
    int64_t val = 0, sum = 0;
    while (ch_recv(&val)) {
        sum += (val % 1000);
    }
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);
    double elapsed = ms() - t0;
    printf("[RESULT] Compute: %.2f ms, Messages: %d, Checksum: %lld\n", elapsed, n, sum);
    return 0;
}
