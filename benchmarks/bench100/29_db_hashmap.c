#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <windows.h>
static double ms() { static LARGE_INTEGER f; static int init=0; if(!init){QueryPerformanceFrequency(&f);init=1;} LARGE_INTEGER c; QueryPerformanceCounter(&c); return (double)c.QuadPart/(double)f.QuadPart*1000.0; }
#define BUCKETS 1000003
typedef struct Entry { char key[20]; long long val; struct Entry* next; } Entry;
static Entry* table[BUCKETS];
static unsigned long djb2(const char* s) { unsigned long h=5381; while(*s) h=((h<<5)+h)+*s++; return h % BUCKETS; }
static void put(const char* k, long long v) {
    unsigned long b = djb2(k);
    Entry* e = (Entry*)malloc(sizeof(Entry));
    strcpy(e->key, k); e->val = v; e->next = table[b]; table[b] = e;
}
static long long get(const char* k) {
    unsigned long b = djb2(k);
    for(Entry* e = table[b]; e; e=e->next) { if(strcmp(e->key, k)==0) return e->val; }
    return 0;
}
int main() {
    int n = 500000; char buf[32];
    double t0 = ms();
    for(int i=0;i<n;i++){sprintf(buf,"key_%d",i);put(buf,(long long)i*7);}
    long long sum=0;
    for(int i=0;i<n;i++){sprintf(buf,"key_%d",i);sum+=get(buf);}
    printf("[RESULT] Compute: %.2f ms, Entries: %d, Checksum: %lld\n", ms()-t0, n, sum);
}
