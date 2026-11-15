#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>

#ifdef _WIN32
#include <windows.h>
#define NOINLINE __declspec(noinline)
static inline double get_time_ms() {
    LARGE_INTEGER freq, t;
    QueryPerformanceFrequency(&freq);
    QueryPerformanceCounter(&t);
    return (double)t.QuadPart * 1000.0 / (double)freq.QuadPart;
}
#else
#include <time.h>
#define NOINLINE __attribute__((noinline))
static inline double get_time_ms() {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (double)ts.tv_sec * 1000.0 + (double)ts.tv_nsec / 1e6;
}
#endif

static inline uint64_t hash64(uint64_t x) {
    x = (x ^ (x >> 30)) * 0xbf58476d1ce4e5b9ULL;
    x = (x ^ (x >> 27)) * 0x94d049bb133111ebULL;
    x = x ^ (x >> 31);
    return x;
}

typedef struct {
    uint8_t occupied;
    int64_t key;
    int64_t val;
} Entry;

typedef struct {
    Entry *entries;
    size_t cap;
    size_t mask;
} HashMap;

HashMap *hashmap_create(size_t min_cap) {
    size_t cap = 16;
    while (cap < min_cap * 2) {
        cap *= 2;
    }
    HashMap *map = (HashMap *)malloc(sizeof(HashMap));
    map->entries = (Entry *)calloc(cap, sizeof(Entry));
    map->cap = cap;
    map->mask = cap - 1;
    return map;
}

void hashmap_put(HashMap *map, int64_t key, int64_t val) {
    size_t idx = hash64((uint64_t)key) & map->mask;
    while (map->entries[idx].occupied) {
        if (map->entries[idx].key == key) {
            map->entries[idx].val = val;
            return;
        }
        idx = (idx + 1) & map->mask;
    }
    map->entries[idx].occupied = 1;
    map->entries[idx].key = key;
    map->entries[idx].val = val;
}

int64_t hashmap_get(HashMap *map, int64_t key, int64_t fallback) {
    size_t idx = hash64((uint64_t)key) & map->mask;
    while (map->entries[idx].occupied) {
        if (map->entries[idx].key == key) {
            return map->entries[idx].val;
        }
        idx = (idx + 1) & map->mask;
    }
    return fallback;
}

void hashmap_free(HashMap *map) {
    free(map->entries);
    free(map);
}

int main() {
    int64_t count = 1000000;
    double t0 = get_time_ms();

    HashMap *map = hashmap_create(count);
    for (int64_t i = 0; i < count; i++) {
        hashmap_put(map, i, i * 2 + 1);
    }

    int64_t sum = 0;
    for (int64_t q = 0; q < count; q++) {
        sum += hashmap_get(map, q, 0);
    }

    double t1 = get_time_ms();
    double ms = t1 - t0;

    printf("RESULT: sum=%lld compute_ms=%.2f\n", (long long)sum, ms);

    hashmap_free(map);
    return 0;
}
