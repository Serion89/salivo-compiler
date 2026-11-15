#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>

typedef struct Node {
    struct Node* left;
    struct Node* right;
    int64_t val;
} Node;

static Node* create_node(int depth, int64_t val) {
    Node* n = (Node*)malloc(sizeof(Node));
    n->val = val;
    if (depth > 0) {
        n->left = create_node(depth - 1, val * 2);
        n->right = create_node(depth - 1, val * 2 + 1);
    } else {
        n->left = NULL;
        n->right = NULL;
    }
    return n;
}

static int64_t check_tree(Node* n) {
    if (!n) return 0;
    return n->val + check_tree(n->left) - check_tree(n->right);
}

static void free_tree(Node* n) {
    if (!n) return;
    free_tree(n->left);
    free_tree(n->right);
    free(n);
}

static int64_t run_tree_bench(int depth, int iters) {
    int64_t total = 0;
    for (int i = 0; i < iters; i++) {
        Node* root = create_node(depth, i + 1);
        total += check_tree(root);
        free_tree(root);
    }
    return total;
}

int main() {
    int depth = 14;
    int iters = 10;
    int64_t chk = run_tree_bench(depth, iters);
    printf("Tree Alloc Complete: checksum=%lld\n", (long long)chk);
    return 0;
}
