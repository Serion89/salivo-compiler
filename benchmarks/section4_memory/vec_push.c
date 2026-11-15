#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>

typedef struct {
    int64_t *data;
    size_t length;
    size_t capacity;
} Vector;

Vector vec_create() {
    Vector v;
    v.capacity = 8;
    v.length = 0;
    v.data = (int64_t *)malloc(v.capacity * sizeof(int64_t));
    return v;
}

void vec_push(Vector *v, int64_t val) {
    if (v->length >= v->capacity) {
        v->capacity *= 2;
        v->data = (int64_t *)realloc(v->data, v->capacity * sizeof(int64_t));
    }
    v->data[v->length++] = val;
}

__declspec(noinline) int64_t run_vec_push(size_t count) {
    Vector v = vec_create();
    for (size_t i = 0; i < count; i++) {
        vec_push(&v, (int64_t)(i * 3 + 1));
    }

    int64_t checksum = 0;
    for (size_t j = 0; j < count; j++) {
        checksum += v.data[j] % 100;
    }
    free(v.data);
    return checksum;
}

int main() {
    size_t n = 2000000;
    int64_t chk = run_vec_push(n);
    printf("Vec Push Complete: checksum=%lld\n", (long long)chk);
    return 0;
}
