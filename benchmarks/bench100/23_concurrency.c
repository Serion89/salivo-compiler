#include <stdio.h>
#include <stdlib.h>
#include <windows.h>
typedef struct { int id; long long result; } WorkItem;
static DWORD WINAPI worker(LPVOID arg) {
    WorkItem* w = (WorkItem*)arg;
    long long sum = 0;
    for (int i = 0; i < 10000; i++) sum += (long long)w->id * i;
    w->result = sum;
    return 0;
}
static double ms() { static LARGE_INTEGER f; static int init=0; if(!init){QueryPerformanceFrequency(&f);init=1;} LARGE_INTEGER c; QueryPerformanceCounter(&c); return (double)c.QuadPart/(double)f.QuadPart*1000.0; }
int main() {
    int n = 1000;
    WorkItem* items = (WorkItem*)malloc(n * sizeof(WorkItem));
    HANDLE* threads = (HANDLE*)malloc(n * sizeof(HANDLE));
    double t0 = ms();
    for (int i = 0; i < n; i++) { items[i].id = i; threads[i] = CreateThread(NULL, 0, worker, &items[i], 0, NULL); }
    WaitForMultipleObjects(n > 64 ? 64 : n, threads, TRUE, INFINITE);
    for (int i = 64; i < n; i += 64) { int batch = (n-i) > 64 ? 64 : (n-i); WaitForMultipleObjects(batch, threads+i, TRUE, INFINITE); }
    long long total = 0;
    for (int i = 0; i < n; i++) { total += items[i].result; CloseHandle(threads[i]); }
    printf("[RESULT] Compute: %.2f ms, Threads: %d, Checksum: %lld\n", ms()-t0, n, total);
    free(items); free(threads);
}
