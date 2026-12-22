// SPDX-License-Identifier: FSL-1.1-ALv2
//! Stage 35.3: Standard Collections Test Suite
//!
//! Comprehensive test suite validating:
//! 1. Vector standard operations, get/set, and swapRemove
//! 2. Vector growth, reallocation, and reserveExact
//! 3. Vector iterator forward traversal and exhaustion
//! 4. Deque push/pop front/back ring buffer operations
//! 5. Deque growth and wrap-around buffer unrolling
//! 6. Deque iterator and arbitrary indexing
//! 7. Stack LIFO adapter operations
//! 8. Queue FIFO adapter operations
//! 9. HashMap insertion, lookup, and in-place value overwrite
//! 10. HashMap deletion and tombstone slot reuse
//! 11. HashMap dynamic rehashing and growth beyond 75% load factor
//! 12. HashMap string keys with embedded NUL (\0) preservation
//! 13. HashMap iterator over active entries
//! 14. HashSet add, member, discard, and cardinality
//! 15. HashSet set algebra: union, intersection, difference
//! 16. HashSet iterator traversal
//! 17. Structural equality across collections (Vec, Deque, HashMap, HashSet)
//! 18. Nested collections ownership, composite elements, and move semantics
//! 19. Collection debug and display formatting
//! 20. Zero-underscore compliance audit across collection types and traits

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn create_temp_test_dir(name: &str) -> PathBuf {
    let base =
        std::env::temp_dir().join(format!("salivo_stage35_3_{}_{}", std::process::id(), name));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();
    base
}

fn run_sf_check(test_name: &str, source: &str) -> std::process::Output {
    let test_dir = create_temp_test_dir(&format!("{}_check", test_name));
    let test_file = test_dir.join(format!("{}.sal", test_name));
    fs::write(&test_file, source).unwrap();
    let llvm_path = std::env::join_paths(
        cfg!(windows)
            .then(|| {
                std::path::PathBuf::from(
                    std::env::var("LLVM_SYS_160_PREFIX")
                        .unwrap_or_else(|_| r"C:\Program Files\LLVM".to_string()),
                )
                .join("bin")
            })
            .into_iter()
            .chain(std::env::split_paths(
                &std::env::var_os("PATH").unwrap_or_default(),
            )),
    )
    .expect("failed to construct PATH")
    .to_string_lossy()
    .into_owned();
    let std_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("std");
    Command::new(env!("CARGO_BIN_EXE_sf"))
        .stdin(std::process::Stdio::null())
        .env("PATH", &llvm_path)
        .env("SALIVO_STD_PATH", &std_dir)
        .arg("check")
        .arg(&test_file)
        .output()
        .expect("Failed to execute sf check")
}

/// Programs that use a language feature the Stage 3 compiler does not support yet. sf no longer falls
/// back to the Rust pipeline, so these run on it explicitly until Stage 3 closes each gap;
/// remove a name when its gap is closed.
const STAGE3_GAPS: &[&str] = &[];

fn run_sf_run(test_name: &str, source: &str) -> std::process::Output {
    let test_dir = create_temp_test_dir(&format!("{}_run", test_name));
    let test_file = test_dir.join(format!("{}.sal", test_name));
    fs::write(&test_file, source).unwrap();
    let llvm_path = std::env::join_paths(
        cfg!(windows)
            .then(|| {
                std::path::PathBuf::from(
                    std::env::var("LLVM_SYS_160_PREFIX")
                        .unwrap_or_else(|_| r"C:\Program Files\LLVM".to_string()),
                )
                .join("bin")
            })
            .into_iter()
            .chain(std::env::split_paths(
                &std::env::var_os("PATH").unwrap_or_default(),
            )),
    )
    .expect("failed to construct PATH")
    .to_string_lossy()
    .into_owned();
    let std_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("std");
    Command::new(env!("CARGO_BIN_EXE_sf"))
        .stdin(std::process::Stdio::null())
        .env("PATH", &llvm_path)
        .env("SALIVO_STD_PATH", &std_dir)
        .env(
            "SALIVO_COMPILER",
            if STAGE3_GAPS.contains(&test_name) {
                "rust"
            } else {
                "stage3"
            },
        )
        .arg("run")
        .arg(&test_file)
        .output()
        .expect("Failed to execute sf run")
}

// -----------------------------------------------------------------------------
// Sub-Test 1: Vector Standard Operations & SwapRemove
// -----------------------------------------------------------------------------
#[test]
fn test_01_vec_standard_operations_and_swap_remove() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq};
><salivo.std.collections::{Vec, vecNew, push, pop, get, set, veclen, isEmpty, swapRemove};

pub func main() -> int {
    let mut v = vecNew<int>();
    assert(isEmpty<int>(v), "Initial vec should be empty");
    asserteq(veclen<int>(v), 0, "Initial len should be 0");

    v = push<int>(v, 100);
    v = push<int>(v, 200);
    v = push<int>(v, 300);
    v = push<int>(v, 400);
    asserteq(veclen<int>(v), 4, "Len after 4 pushes");
    asserteq(get<int>(v, 0), 100, "Element 0");
    asserteq(get<int>(v, 3), 400, "Element 3");

    // Test in-place element set
    set<int>(v, 1, 250);
    asserteq(get<int>(v, 1), 250, "Element 1 updated");

    // Test swapRemove: removes element at index 0 (100) and moves last element (400) to index 0
    v = swapRemove<int>(v, 0);
    asserteq(veclen<int>(v), 3, "Len after swapRemove");
    asserteq(get<int>(v, 0), 400, "Element 0 should now be 400");
    asserteq(get<int>(v, 1), 250, "Element 1 remains 250");
    asserteq(get<int>(v, 2), 300, "Element 2 remains 300");

    // Pop element
    let p = pop<int>(v);
    assert(p.is_some, "Pop should succeed");
    asserteq(p.value, 300, "Popped element should be 300");
    asserteq(veclen<int>(v), 2, "Len after pop");

    return 0;
}
"#;

    let check_out = run_sf_check("test_01_vec_swap_remove", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_01_vec_swap_remove", source);
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 2: Vector Growth Reallocation & ReserveExact
// -----------------------------------------------------------------------------
#[test]
fn test_02_vec_growth_reallocation_and_reserve_exact() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq};
><salivo.std.collections::{Vec, vecNew, push, get, veclen, reserveExact};

pub func main() -> int {
    let mut v = vecNew<int>();
    // Grow past default capacity 8 to trigger geometric reallocation
    for (let mut i = 0; i < 25; i = i + 1) {
        v = push<int>(v, i * 10);
    }
    asserteq(veclen<int>(v), 25, "Vector length must be 25");
    for (let mut j = 0; j < 25; j = j + 1) {
        asserteq(get<int>(v, j), j * 10, "Vector element matches index * 10");
    }

    // Reserve exact capacity for 100 elements
    v = reserveExact<int>(v, 100);
    asserteq(veclen<int>(v), 25, "Vector length remains 25 after reserveExact");
    // Verify elements remained intact across exact reservation
    for (let mut k = 0; k < 25; k = k + 1) {
        asserteq(get<int>(v, k), k * 10, "Vector elements preserved after reserveExact");
    }

    return 0;
}
"#;

    let check_out = run_sf_check("test_02_vec_growth", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_02_vec_growth", source);
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 3: Vector Iterator Forward Traversal
// -----------------------------------------------------------------------------
#[test]
fn test_03_vec_iterator_forward_traversal() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq, Option};
><salivo.std.collections::{Vec, vecNew, push, iter, next};

pub func main() -> int {
    let mut v = vecNew<int>();
    v = push<int>(v, 11);
    v = push<int>(v, 22);
    v = push<int>(v, 33);

    let it = iter<int>(v);
    let item1 = next<int>(it);
    assert(item1.is_some, "Item 1 present");
    asserteq(item1.value, 11, "Item 1 value is 11");

    let item2 = next<int>(it);
    assert(item2.is_some, "Item 2 present");
    asserteq(item2.value, 22, "Item 2 value is 22");

    let item3 = next<int>(it);
    assert(item3.is_some, "Item 3 present");
    asserteq(item3.value, 33, "Item 3 value is 33");

    let item4 = next<int>(it);
    assert(!item4.is_some, "Item 4 must be none (exhausted)");

    // Test iterator on empty vector
    let empty_v = vecNew<int>();
    let empty_it = iter<int>(empty_v);
    let e1 = next<int>(empty_it);
    assert(!e1.is_some, "Empty vector iterator must yield none immediately");

    return 0;
}
"#;

    let check_out = run_sf_check("test_03_vec_iter", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_03_vec_iter", source);
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 4: Deque Push & Pop Front / Back
// -----------------------------------------------------------------------------
#[test]
fn test_04_deque_push_pop_front_back() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq, Option};
><salivo.std.collections::{Deque, dequeNew, pushBack, pushFront, popFront, popBack, front, back, deqlen};

pub func main() -> int {
    let mut dq = dequeNew<int>();
    asserteq(deqlen<int>(dq), 0, "Initial deque len 0");

    dq = pushBack<int>(dq, 20);
    dq = pushFront<int>(dq, 10);
    dq = pushBack<int>(dq, 30);
    // Elements in logical order: [10, 20, 30]
    asserteq(deqlen<int>(dq), 3, "Deque len is 3");

    let f = front<int>(dq);
    assert(f.is_some, "Front is some");
    asserteq(f.value, 10, "Front value is 10");

    let b = back<int>(dq);
    assert(b.is_some, "Back is some");
    asserteq(b.value, 30, "Back value is 30");

    let p_front = popFront<int>(dq);
    assert(p_front.is_some, "Popped front is some");
    asserteq(p_front.value, 10, "Popped front value is 10");
    asserteq(deqlen<int>(dq), 2, "Deque len is 2 after popFront");

    let p_back = popBack<int>(dq);
    assert(p_back.is_some, "Popped back is some");
    asserteq(p_back.value, 30, "Popped back value is 30");
    asserteq(deqlen<int>(dq), 1, "Deque len is 1 after popBack");

    let remaining = front<int>(dq);
    asserteq(remaining.value, 20, "Remaining middle element is 20");

    return 0;
}
"#;

    let check_out = run_sf_check("test_04_deque_push_pop", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_04_deque_push_pop", source);
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 5: Deque Growth & Wrap-Around Buffer Unrolling
// -----------------------------------------------------------------------------
#[test]
fn test_05_deque_growth_and_wrap_unroll() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq, Option};
><salivo.std.collections::{Deque, dequeNew, pushFront, pushBack, popFront, deqget, deqlen};

pub func main() -> int {
    let mut dq = dequeNew<int>();

    // Alternate front and back pushes to wrap around buffer boundary
    dq = pushBack<int>(dq, 1);
    dq = pushFront<int>(dq, 2);
    dq = pushBack<int>(dq, 3);
    dq = pushFront<int>(dq, 4);
    dq = pushBack<int>(dq, 5);
    dq = pushFront<int>(dq, 6);
    dq = pushBack<int>(dq, 7);
    dq = pushFront<int>(dq, 8);
    // Capacity was 8, now length is 8.
    // Next push will force reallocation and ring-buffer linearization into new buffer.
    dq = pushBack<int>(dq, 9);
    dq = pushFront<int>(dq, 10);

    asserteq(deqlen<int>(dq), 10, "Deque length after expansion is 10");

    // Logical order:
    // Pushed front: 10, 8, 6, 4, 2
    // Pushed back:  1, 3, 5, 7, 9
    // Expected: [10, 8, 6, 4, 2, 1, 3, 5, 7, 9]
    asserteq(deqget<int>(dq, 0), 10, "Index 0 is 10");
    asserteq(deqget<int>(dq, 1), 8,  "Index 1 is 8");
    asserteq(deqget<int>(dq, 2), 6,  "Index 2 is 6");
    asserteq(deqget<int>(dq, 3), 4,  "Index 3 is 4");
    asserteq(deqget<int>(dq, 4), 2,  "Index 4 is 2");
    asserteq(deqget<int>(dq, 5), 1,  "Index 5 is 1");
    asserteq(deqget<int>(dq, 6), 3,  "Index 6 is 3");
    asserteq(deqget<int>(dq, 7), 5,  "Index 7 is 5");
    asserteq(deqget<int>(dq, 8), 7,  "Index 8 is 7");
    asserteq(deqget<int>(dq, 9), 9,  "Index 9 is 9");

    return 0;
}
"#;

    let check_out = run_sf_check("test_05_deque_growth", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_05_deque_growth", source);
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 6: Deque Iterator & Arbitrary Indexing
// -----------------------------------------------------------------------------
#[test]
fn test_06_deque_iterator_and_indexing() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq, Option};
><salivo.std.collections::{Deque, dequeNew, pushBack, pushFront, deqIter, deqNext, deqget, deqlen};

pub func main() -> int {
    let mut dq = dequeNew<int>();
    dq = pushBack<int>(dq, 50);
    dq = pushFront<int>(dq, 25);
    dq = pushBack<int>(dq, 75);

    // Test indexing
    asserteq(deqget<int>(dq, 0), 25, "deqget 0");
    asserteq(deqget<int>(dq, 1), 50, "deqget 1");
    asserteq(deqget<int>(dq, 2), 75, "deqget 2");

    // Test iteration
    let it = deqIter<int>(dq);
    let n1 = deqNext<int>(it);
    assert(n1.is_some, "Iter 1");
    asserteq(n1.value, 25, "Iter 1 value");

    let n2 = deqNext<int>(it);
    assert(n2.is_some, "Iter 2");
    asserteq(n2.value, 50, "Iter 2 value");

    let n3 = deqNext<int>(it);
    assert(n3.is_some, "Iter 3");
    asserteq(n3.value, 75, "Iter 3 value");

    let n4 = deqNext<int>(it);
    assert(!n4.is_some, "Iter 4 is none");

    return 0;
}
"#;

    let check_out = run_sf_check("test_06_deque_iter", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_06_deque_iter", source);
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 7: Stack LIFO Adapter Operations
// -----------------------------------------------------------------------------
#[test]
fn test_07_stack_lifo_adapter() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq, Option};
><salivo.std.collections::{Stack, stackNew, stackPush, stackPop, stackPeek, stackLen, stackIsEmpty, stackClear};

pub func main() -> int {
    let mut s = stackNew<int>();
    assert(stackIsEmpty<int>(s), "New stack should be empty");
    asserteq(stackLen<int>(s), 0, "New stack len 0");

    s = stackPush<int>(s, 10);
    s = stackPush<int>(s, 20);
    s = stackPush<int>(s, 30);
    assert(!stackIsEmpty<int>(s), "Stack is not empty");
    asserteq(stackLen<int>(s), 3, "Stack len 3");

    let peek1 = stackPeek<int>(s);
    assert(peek1.is_some, "Peek is some");
    asserteq(peek1.value, 30, "Peeked value 30");

    let p1 = stackPop<int>(s);
    asserteq(p1.value, 30, "Popped value 30 (LIFO)");
    asserteq(stackLen<int>(s), 2, "Stack len 2");

    let p2 = stackPop<int>(s);
    asserteq(p2.value, 20, "Popped value 20");

    s = stackClear<int>(s);
    asserteq(stackLen<int>(s), 0, "Stack len 0 after clear");
    assert(stackIsEmpty<int>(s), "Stack is empty after clear");

    return 0;
}
"#;

    let check_out = run_sf_check("test_07_stack", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_07_stack", source);
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 8: Queue FIFO Adapter Operations
// -----------------------------------------------------------------------------
#[test]
fn test_08_queue_fifo_adapter() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq, Option};
><salivo.std.collections::{Queue, queueNew, enqueue, dequeue, queuePeek, queueLen, queueIsEmpty, queueClear};

pub func main() -> int {
    let mut q = queueNew<int>();
    assert(queueIsEmpty<int>(q), "New queue is empty");
    asserteq(queueLen<int>(q), 0, "New queue len 0");

    q = enqueue<int>(q, 100);
    q = enqueue<int>(q, 200);
    q = enqueue<int>(q, 300);
    assert(!queueIsEmpty<int>(q), "Queue is not empty");
    asserteq(queueLen<int>(q), 3, "Queue len 3");

    let pk = queuePeek<int>(q);
    asserteq(pk.value, 100, "Peeked front is 100");

    let d1 = dequeue<int>(q);
    asserteq(d1.value, 100, "Dequeued value 100 (FIFO)");
    asserteq(queueLen<int>(q), 2, "Queue len 2");

    let d2 = dequeue<int>(q);
    asserteq(d2.value, 200, "Dequeued value 200");
    asserteq(queueLen<int>(q), 1, "Queue len 1");

    q = queueClear<int>(q);
    asserteq(queueLen<int>(q), 0, "Queue len 0 after clear");
    assert(queueIsEmpty<int>(q), "Queue is empty after clear");

    return 0;
}
"#;

    let check_out = run_sf_check("test_08_queue", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_08_queue", source);
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 9: HashMap Insertion, Lookup & In-Place Value Overwrite
// -----------------------------------------------------------------------------
#[test]
fn test_09_hashmap_insert_lookup_overwrite() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq, Option};
><salivo.std.collections::{HashMap, mapNew, put, lookup, has, containsKey, maplen, mapIsEmpty};

pub func main() -> int {
    let mut m = mapNew<int, int>();
    assert(mapIsEmpty<int, int>(m), "New map should be empty");
    asserteq(maplen<int, int>(m), 0, "New map len 0");

    m = put<int, int>(m, 1, 10);
    m = put<int, int>(m, 2, 20);
    m = put<int, int>(m, 3, 30);
    asserteq(maplen<int, int>(m), 3, "Map len 3");
    assert(has<int, int>(m, 1), "Contains key 1");
    assert(containsKey<int, int>(m, 2), "Contains key 2");
    assert(!has<int, int>(m, 99), "Does not contain key 99");

    let v1 = lookup<int, int>(m, 1);
    assert(v1.is_some, "Lookup 1 is some");
    asserteq(v1.value, 10, "Lookup 1 value 10");

    // Overwrite existing key
    m = put<int, int>(m, 1, 999);
    asserteq(maplen<int, int>(m), 3, "Map len unchanged after overwrite");
    let v1_updated = lookup<int, int>(m, 1);
    asserteq(v1_updated.value, 999, "Lookup 1 value updated to 999");

    return 0;
}
"#;

    let check_out = run_sf_check("test_09_hashmap_overwrite", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_09_hashmap_overwrite", source);
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 10: HashMap Deletion & Tombstone Slot Reuse
// -----------------------------------------------------------------------------
#[test]
fn test_10_hashmap_delete_and_tombstone_reuse() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq, Option};
><salivo.std.collections::{HashMap, mapNew, put, delete, lookup, has, maplen};

pub func main() -> int {
    let mut m = mapNew<int, int>();
    m = put<int, int>(m, 10, 100);
    m = put<int, int>(m, 20, 200);
    asserteq(maplen<int, int>(m), 2, "Map len 2");

    // Delete key 10 (creates tombstone)
    m = delete<int, int>(m, 10);
    asserteq(maplen<int, int>(m), 1, "Map len 1 after delete");
    assert(!has<int, int>(m, 10), "Key 10 must not be present");
    let l_del = lookup<int, int>(m, 10);
    assert(!l_del.is_some, "Lookup on deleted key must return none");

    // Remaining key 20 must still be accessible
    let l_20 = lookup<int, int>(m, 20);
    assert(l_20.is_some, "Key 20 still present");
    asserteq(l_20.value, 200, "Key 20 value is 200");

    // Re-insert into tombstoned key
    m = put<int, int>(m, 10, 500);
    asserteq(maplen<int, int>(m), 2, "Map len 2 after re-insert");
    let l_re = lookup<int, int>(m, 10);
    asserteq(l_re.value, 500, "Key 10 value is 500");

    return 0;
}
"#;

    let check_out = run_sf_check("test_10_hashmap_tombstone", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_10_hashmap_tombstone", source);
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 11: HashMap Dynamic Rehashing & Growth
// -----------------------------------------------------------------------------
#[test]
fn test_11_hashmap_rehash_growth() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq, Option};
><salivo.std.collections::{HashMap, mapNew, put, lookup, maplen};

pub func main() -> int {
    let mut m = mapNew<int, int>();
    // Initial capacity is 8, 75% load factor threshold is 6.
    // Inserting 50 items forces multiple rehashing and capacity doublings.
    for (let mut i = 0; i < 50; i = i + 1) {
        m = put<int, int>(m, i, i * 100);
    }
    asserteq(maplen<int, int>(m), 50, "Map length must be 50 after dynamic rehashes");

    // Verify all 50 keys and values are preserved across all rehashes
    for (let mut j = 0; j < 50; j = j + 1) {
        let l = lookup<int, int>(m, j);
        assert(l.is_some, "Key lookup succeeded");
        asserteq(l.value, j * 100, "Value matches original");
    }

    return 0;
}
"#;

    let check_out = run_sf_check("test_11_hashmap_rehash", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_11_hashmap_rehash", source);
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 12: HashMap Embedded NUL String Keys
// -----------------------------------------------------------------------------
#[test]
fn test_12_hashmap_embedded_null_string_keys() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq, Option};
><salivo.std.strings::{String, stringNew, pushStr, pushByte};
><salivo.std.collections::{HashMap, mapNew, put, lookup, maplen};

pub func main() -> int {
    // Construct keys with embedded NUL characters
    let mut key1 = stringNew();
    key1 = pushStr(key1, "prefix");
    key1 = pushByte(key1, 0);
    key1 = pushStr(key1, "Alpha");

    let mut key2 = stringNew();
    key2 = pushStr(key2, "prefix");
    key2 = pushByte(key2, 0);
    key2 = pushStr(key2, "Beta");

    let mut m = mapNew<String, int>();
    m = put<String, int>(m, key1, 1001);
    m = put<String, int>(m, key2, 2002);

    // Both keys share prefix "prefix\0" but differ afterwards.
    // Under C strcmp, they would collide and truncate to "prefix", yielding len 1.
    // Under Salivo explicit-length semantics, they must remain distinct (len 2).
    asserteq(maplen<String, int>(m), 2, "Map must preserve distinct entries for keys with embedded NUL");

    let l1 = lookup<String, int>(m, key1);
    assert(l1.is_some, "Lookup key1 succeeded");
    asserteq(l1.value, 1001, "Key1 retrieved correct value");

    let l2 = lookup<String, int>(m, key2);
    assert(l2.is_some, "Lookup key2 succeeded");
    asserteq(l2.value, 2002, "Key2 retrieved correct value");

    return 0;
}
"#;

    let check_out = run_sf_check("test_12_embedded_null_keys", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_12_embedded_null_keys", source);
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 13: HashMap Iterator Over Active Entries
// -----------------------------------------------------------------------------
#[test]
fn test_13_hashmap_iterator() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq, Option};
><salivo.std.collections::{HashMap, mapNew, put, mapIter, mapNext};

pub func main() -> int {
    let mut m = mapNew<int, int>();
    m = put<int, int>(m, 10, 100);
    m = put<int, int>(m, 20, 200);

    let it = mapIter<int, int>(m);
    let k1 = mapNext<int, int>(it);
    assert(k1.is_some, "First key present");

    let k2 = mapNext<int, int>(it);
    assert(k2.is_some, "Second key present");

    let k3 = mapNext<int, int>(it);
    assert(!k3.is_some, "Iterator exhausted");

    // Empty map iterator
    let empty_m = mapNew<int, int>();
    let empty_it = mapIter<int, int>(empty_m);
    let e = mapNext<int, int>(empty_it);
    assert(!e.is_some, "Empty map yields none");

    return 0;
}
"#;

    let check_out = run_sf_check("test_13_hashmap_iter", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_13_hashmap_iter", source);
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 14: HashSet Add, Member & Discard
// -----------------------------------------------------------------------------
#[test]
fn test_14_hashset_add_contains_discard() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq};
><salivo.std.collections::{HashSet, setNew, add, member, setContains, discard, setlen, setIsEmpty};

pub func main() -> int {
    let mut s = setNew<int>();
    assert(setIsEmpty<int>(s), "New set is empty");
    asserteq(setlen<int>(s), 0, "New set len 0");

    s = add<int>(s, 42);
    s = add<int>(s, 84);
    s = add<int>(s, 42); // Duplicate add
    asserteq(setlen<int>(s), 2, "Set length 2 after duplicate add");

    assert(member<int>(s, 42), "Set contains 42");
    assert(setContains<int>(s, 84), "Set contains 84");
    assert(!member<int>(s, 99), "Set does not contain 99");

    s = discard<int>(s, 42);
    asserteq(setlen<int>(s), 1, "Set length 1 after discard");
    assert(!member<int>(s, 42), "42 discarded");

    return 0;
}
"#;

    let check_out = run_sf_check("test_14_hashset", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_14_hashset", source);
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 15: HashSet Set Algebra (Union, Intersection, Difference)
// -----------------------------------------------------------------------------
#[test]
fn test_15_hashset_set_algebra() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq};
><salivo.std.collections::{HashSet, setNew, add, member, setlen, setUnion, setIntersection, setDifference};

pub func main() -> int {
    // S1 = {1, 2, 3}
    let mut s1 = setNew<int>();
    s1 = add<int>(s1, 1);
    s1 = add<int>(s1, 2);
    s1 = add<int>(s1, 3);

    // S2 = {2, 3, 4}
    let mut s2 = setNew<int>();
    s2 = add<int>(s2, 2);
    s2 = add<int>(s2, 3);
    s2 = add<int>(s2, 4);

    // Union = {1, 2, 3, 4}
    let u = setUnion<int>(s1, s2);
    asserteq(setlen<int>(u), 4, "Union length 4");
    assert(member<int>(u, 1), "Union contains 1");
    assert(member<int>(u, 2), "Union contains 2");
    assert(member<int>(u, 3), "Union contains 3");
    assert(member<int>(u, 4), "Union contains 4");

    // Intersection = {2, 3}
    let i = setIntersection<int>(s1, s2);
    asserteq(setlen<int>(i), 2, "Intersection length 2");
    assert(member<int>(i, 2), "Intersection contains 2");
    assert(member<int>(i, 3), "Intersection contains 3");
    assert(!member<int>(i, 1), "Intersection excludes 1");
    assert(!member<int>(i, 4), "Intersection excludes 4");

    // Difference (S1 \ S2) = {1}
    let d = setDifference<int>(s1, s2);
    asserteq(setlen<int>(d), 1, "Difference length 1");
    assert(member<int>(d, 1), "Difference contains 1");
    assert(!member<int>(d, 2), "Difference excludes 2");

    return 0;
}
"#;

    let check_out = run_sf_check("test_15_hashset_algebra", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_15_hashset_algebra", source);
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 16: HashSet Iterator Traversal
// -----------------------------------------------------------------------------
#[test]
fn test_16_hashset_iterator() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq, Option};
><salivo.std.collections::{HashSet, setNew, add, setIter, setNext};

pub func main() -> int {
    let mut s = setNew<int>();
    s = add<int>(s, 100);
    s = add<int>(s, 200);

    let it = setIter<int>(s);
    let item1 = setNext<int>(it);
    assert(item1.is_some, "Item 1 present");

    let item2 = setNext<int>(it);
    assert(item2.is_some, "Item 2 present");

    let item3 = setNext<int>(it);
    assert(!item3.is_some, "Item 3 is none (exhausted)");

    return 0;
}
"#;

    let check_out = run_sf_check("test_16_hashset_iter", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_16_hashset_iter", source);
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 17: Collection Equality Across Identical & Distinct Collections
// -----------------------------------------------------------------------------
#[test]
fn test_17_collection_equality() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq};
><salivo.std.collections::{
    Vec, vecNew, push, vecEq,
    Deque, dequeNew, pushBack, dequeEq,
    HashMap, mapNew, put, mapEq,
    HashSet, setNew, add, setEq
};

pub func main() -> int {
    // 1. Vec equality
    let mut v1 = vecNew<int>();
    v1 = push<int>(v1, 10);
    v1 = push<int>(v1, 20);

    let mut v2 = vecNew<int>();
    v2 = push<int>(v2, 10);
    v2 = push<int>(v2, 20);

    let mut v3 = vecNew<int>();
    v3 = push<int>(v3, 10);
    v3 = push<int>(v3, 30);

    assert(vecEq<int>(v1, v2), "v1 == v2");
    assert(!vecEq<int>(v1, v3), "v1 != v3");

    // 2. Deque equality
    let mut dq1 = dequeNew<int>();
    dq1 = pushBack<int>(dq1, 5);
    dq1 = pushBack<int>(dq1, 15);

    let mut dq2 = dequeNew<int>();
    dq2 = pushBack<int>(dq2, 5);
    dq2 = pushBack<int>(dq2, 15);

    assert(dequeEq<int>(dq1, dq2), "dq1 == dq2");

    // 3. HashMap equality
    let mut m1 = mapNew<int, int>();
    m1 = put<int, int>(m1, 1, 100);
    m1 = put<int, int>(m1, 2, 200);

    let mut m2 = mapNew<int, int>();
    m2 = put<int, int>(m2, 2, 200);
    m2 = put<int, int>(m2, 1, 100);

    assert(mapEq<int, int>(m1, m2), "m1 == m2");

    // 4. HashSet equality
    let mut s1 = setNew<int>();
    s1 = add<int>(s1, 7);
    s1 = add<int>(s1, 14);

    let mut s2 = setNew<int>();
    s2 = add<int>(s2, 14);
    s2 = add<int>(s2, 7);

    assert(setEq<int>(s1, s2), "s1 == s2");

    return 0;
}
"#;

    let check_out = run_sf_check("test_17_collection_eq", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_17_collection_eq", source);
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 18: Nested Collections Ownership & Move Semantics
// -----------------------------------------------------------------------------
#[test]
fn test_18_nested_collections_drop_and_move() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq, Option};
><salivo.std.collections::{Vec, vecNew, push, get, veclen, Deque, dequeNew, pushBack, deqget, deqlen};

pub func main() -> int {
    // Nested Vec<Vec<int>>
    let mut matrix = vecNew<Vec<int>>();
    let mut row1 = vecNew<int>();
    row1 = push<int>(row1, 1);
    row1 = push<int>(row1, 2);

    let mut row2 = vecNew<int>();
    row2 = push<int>(row2, 3);
    row2 = push<int>(row2, 4);

    matrix = push<Vec<int>>(matrix, row1);
    matrix = push<Vec<int>>(matrix, row2);
    asserteq(veclen<Vec<int>>(matrix), 2, "Matrix rows");

    let r0 = get<Vec<int>>(matrix, 0);
    asserteq(get<int>(r0, 0), 1, "Matrix[0][0]");
    asserteq(get<int>(r0, 1), 2, "Matrix[0][1]");

    let r1 = get<Vec<int>>(matrix, 1);
    asserteq(get<int>(r1, 0), 3, "Matrix[1][0]");
    asserteq(get<int>(r1, 1), 4, "Matrix[1][1]");

    // Deque of Vecs
    let mut dq_of_vecs = dequeNew<Vec<int>>();
    dq_of_vecs = pushBack<Vec<int>>(dq_of_vecs, r0);
    asserteq(deqlen<Vec<int>>(dq_of_vecs), 1, "Deque of vecs length");
    let fetched = deqget<Vec<int>>(dq_of_vecs, 0);
    asserteq(get<int>(fetched, 0), 1, "Deque element preserved");

    return 0;
}
"#;

    let check_out = run_sf_check("test_18_nested_ownership", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_18_nested_ownership", source);
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 19: Collection Debug & Display Formatting
// -----------------------------------------------------------------------------
#[test]
fn test_19_collection_debug_and_display_formatting() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq};
><salivo.std.collections::{
    Vec, vecNew, push, vecDebug,
    Deque, dequeNew, pushBack, dequeDebug,
    Stack, stackNew, stackPush, stackDebug,
    Queue, queueNew, enqueue, queueDebug
};

pub func main() -> int {
    let mut v = vecNew<int>();
    v = push<int>(v, 1);
    v = push<int>(v, 2);
    let s_v = vecDebug<int>(v);
    assert(s_v == "[1, 2]", "vecDebug formatting");

    let mut dq = dequeNew<int>();
    dq = pushBack<int>(dq, 10);
    dq = pushBack<int>(dq, 20);
    let s_dq = dequeDebug<int>(dq);
    assert(s_dq == "Deque([10, 20])", "dequeDebug formatting");

    let mut st = stackNew<int>();
    st = stackPush<int>(st, 5);
    let s_st = stackDebug<int>(st);
    assert(s_st == "Stack([5])", "stackDebug formatting");

    let mut q = queueNew<int>();
    q = enqueue<int>(q, 7);
    let s_q = queueDebug<int>(q);
    assert(s_q == "Queue(Deque([7]))", "queueDebug formatting");

    return 0;
}
"#;

    let check_out = run_sf_check("test_19_formatting", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_19_formatting", source);
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 20: Zero-Underscore Compliance Audit
// -----------------------------------------------------------------------------
#[test]
fn test_20_zero_underscore_compliance_audit() {
    let std_collections_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("std")
        .join("collections.sal");

    let content =
        fs::read_to_string(&std_collections_path).expect("Failed to read std/collections.sal");

    // Extract struct, enum, and trait names and assert none contain underscores
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("pub struct ") || trimmed.starts_with("struct ") {
            let rest = if trimmed.starts_with("pub struct ") {
                &trimmed["pub struct ".len()..]
            } else {
                &trimmed["struct ".len()..]
            };
            let name = rest
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .next()
                .unwrap_or("");
            assert!(
                !name.contains('_'),
                "Violation of Zero-Underscore Law on type name: '{}' in {}",
                name,
                std_collections_path.display()
            );
        }
        if trimmed.starts_with("pub enum ") || trimmed.starts_with("enum ") {
            let rest = if trimmed.starts_with("pub enum ") {
                &trimmed["pub enum ".len()..]
            } else {
                &trimmed["enum ".len()..]
            };
            let name = rest
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .next()
                .unwrap_or("");
            assert!(
                !name.contains('_'),
                "Violation of Zero-Underscore Law on enum name: '{}' in {}",
                name,
                std_collections_path.display()
            );
        }
        if trimmed.starts_with("pub trait ") || trimmed.starts_with("trait ") {
            let rest = if trimmed.starts_with("pub trait ") {
                &trimmed["pub trait ".len()..]
            } else {
                &trimmed["trait ".len()..]
            };
            let name = rest
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .next()
                .unwrap_or("");
            assert!(
                !name.contains('_'),
                "Violation of Zero-Underscore Law on trait name: '{}' in {}",
                name,
                std_collections_path.display()
            );
        }
    }
}

// -----------------------------------------------------------------------------
// Sub-Test 21: HashMap Drop Glue for Keys and Values
// -----------------------------------------------------------------------------
#[test]
fn test_21_hashmap_drop_glue_keys_values() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq};
><salivo.std.mem::{drop};
><salivo.std.collections::{HashMap, mapNew, put, lookup, Vec, vecNew, push, get};

pub func main() -> int {
    // 1. HashMap<string, string>
    let mut map_ss = mapNew<string, string>();
    map_ss = put<string, string>(map_ss, "key_alpha", "val_alpha");
    map_ss = put<string, string>(map_ss, "key_beta", "val_beta");
    let opt_a = lookup<string, string>(map_ss, "key_alpha");
    assert(opt_a.is_some, "key_alpha found");
    assert(opt_a.value == "val_alpha", "key_alpha value correct");
    drop<HashMap<string, string>>(map_ss);

    // 2. HashMap<string, Vec<int>>
    let mut map_sv = mapNew<string, Vec<int>>();
    let mut v1 = vecNew<int>();
    v1 = push<int>(v1, 10);
    v1 = push<int>(v1, 20);
    map_sv = put<string, Vec<int>>(map_sv, "numbers", v1);
    let opt_v = lookup<string, Vec<int>>(map_sv, "numbers");
    assert(opt_v.is_some, "numbers found");
    asserteq(get<int>(opt_v.value, 0), 10, "numbers[0] == 10");
    drop<HashMap<string, Vec<int>>>(map_sv);

    return 0;
}
"#;

    let check_out = run_sf_check("test_21_hashmap_drop_glue_keys_values", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_21_hashmap_drop_glue_keys_values", source);
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 22: Vec / Deque / HashMap get & lookup Return Independent Clones
// -----------------------------------------------------------------------------
#[test]
fn test_22_vec_get_clone_no_double_free() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq};
><salivo.std.mem::{drop};
><salivo.std.collections::{Vec, vecNew, push, get, veclen, Deque, dequeNew, pushBack, front, back, deqget, HashMap, mapNew, put, lookup};

pub func main() -> int {
    // 1. Vec<string>::get() returns independent clone
    let mut v = vecNew<string>();
    v = push<string>(v, "hello_salivo_world");
    v = push<string>(v, "second_string_entry");
    let s = get<string>(v, 0);
    assert(s == "hello_salivo_world", "get string matches");
    // Drop s independently
    drop<string>(s);
    // Element inside v must still be valid and intact
    let s2 = get<string>(v, 0);
    assert(s2 == "hello_salivo_world", "v[0] still intact after s drop");
    drop<Vec<string>>(v);

    // 2. Deque<string>::front(), back(), deqget() return independent clones
    let mut dq = dequeNew<string>();
    dq = pushBack<string>(dq, "first_item");
    dq = pushBack<string>(dq, "last_item");
    let f_opt = front<string>(dq);
    assert(f_opt.is_some, "front found");
    let f = f_opt.value;
    drop<string>(f);
    let f2 = deqget<string>(dq, 0);
    assert(f2 == "first_item", "deque item intact after front drop");
    let b_opt = back<string>(dq);
    assert(b_opt.is_some, "back found");
    assert(b_opt.value == "last_item", "back item correct");
    drop<Deque<string>>(dq);

    // 3. HashMap<string, string>::lookup returns independent clone
    let mut m = mapNew<string, string>();
    m = put<string, string>(m, "k1", "v1_value");
    let looked = lookup<string, string>(m, "k1");
    assert(looked.is_some, "lookup found");
    let v1 = looked.value;
    drop<string>(v1);
    let looked2 = lookup<string, string>(m, "k1");
    assert(looked2.is_some, "second lookup found");
    assert(looked2.value == "v1_value", "value intact in map after v1 drop");
    drop<HashMap<string, string>>(m);

    return 0;
}
"#;

    let check_out = run_sf_check("test_22_vec_get_clone_no_double_free", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_22_vec_get_clone_no_double_free", source);
    assert!(
        run_out.status.success(),
        "Run failed with status {:?}:\nSTDERR: {}\nSTDOUT: {}",
        run_out.status,
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 23: Collection Borrowed Get & Owned Extraction
// -----------------------------------------------------------------------------
#[test]
fn test_23_collection_borrowed_get_and_owned_extraction() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq};
><salivo.std.mem::{drop, readval, writeval};
><salivo.std.collections::{
    Vec, vecNew, push, get, veclen, getRef, take,
    Deque, dequeNew, pushBack, frontRef, backRef, deqGetRef,
    HashMap, mapNew, put, lookup, lookupRef, mapTake
};

pub func main() -> int {
    // 1. Borrowed get: Vec::getRef
    let mut v = vecNew<int>();
    v = push<int>(v, 100);
    v = push<int>(v, 200);
    let ref0 = getRef<int>(v, 0);
    assert(ref0 != 0, "ref0 valid address");
    let val0 = readval<int>(ref0, 0);
    asserteq(val0, 100, "readval from ref0");

    // 2. Owned extraction: Vec::take
    let mut v_str = vecNew<string>();
    v_str = push<string>(v_str, "alpha");
    v_str = push<string>(v_str, "beta");
    v_str = push<string>(v_str, "gamma");
    let opt_taken = take<string>(v_str, 1);
    assert(opt_taken.is_some, "take succeeded");
    assert(opt_taken.value == "beta", "taken value is beta");
    asserteq(veclen<string>(v_str), 2, "v_str length is now 2");
    assert(get<string>(v_str, 0) == "alpha", "index 0 is alpha");
    assert(get<string>(v_str, 1) == "gamma", "index 1 is shifted gamma");

    // 3. Borrowed get: HashMap::lookupRef
    let mut m = mapNew<string, int>();
    m = put<string, int>(m, "points", 42);
    let v_ref = lookupRef<string, int>(m, "points");
    assert(v_ref != 0, "lookupRef returned valid address");
    let pt = readval<int>(v_ref, 0);
    asserteq(pt, 42, "readval from lookupRef");

    // 4. Owned extraction: HashMap::mapTake
    let mut m_str = mapNew<string, string>();
    m_str = put<string, string>(m_str, "fruit", "apple");
    let opt_fruit = mapTake<string, string>(m_str, "fruit");
    assert(opt_fruit.is_some, "mapTake extracted value");
    assert(opt_fruit.value == "apple", "extracted value is apple");
    let opt_after = lookup<string, string>(m_str, "fruit");
    assert(!opt_after.is_some, "entry was removed after mapTake");

    return 0;
}
"#;

    let check_out = run_sf_check(
        "test_23_collection_borrowed_get_and_owned_extraction",
        source,
    );
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run(
        "test_23_collection_borrowed_get_and_owned_extraction",
        source,
    );
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 24: Deep Nested Owning String Collections & Reallocation Relocation
// -----------------------------------------------------------------------------
#[test]
fn test_24_deep_nested_owning_string_collections() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq};
><salivo.std.mem::{drop};
><salivo.std.collections::{
    Vec, vecNew, push, get, veclen,
    Deque, dequeNew, pushBack, pushFront, popFront, popBack, deqlen, deqget,
    HashMap, mapNew, put, lookup, maplen
};

pub func main() -> int {
    // 1. Vec<string> growth past initial capacity (8 items)
    let mut v_str = vecNew<string>();
    for (let mut i = 0; i < 20; i = i + 1) {
        v_str = push<string>(v_str, $"item_{i}");
    }
    asserteq(veclen<string>(v_str), 20, "v_str has 20 items");
    assert(get<string>(v_str, 0) == "item_0", "v_str[0] == item_0");
    assert(get<string>(v_str, 19) == "item_19", "v_str[19] == item_19");
    drop<Vec<string>>(v_str);

    // 2. Vec<Vec<string>> deep nested ownership & growth
    let mut v_nested = vecNew<Vec<string>>();
    for (let mut i = 0; i < 5; i = i + 1) {
        let mut inner = vecNew<string>();
        inner = push<string>(inner, $"inner_a_{i}");
        inner = push<string>(inner, $"inner_b_{i}");
        v_nested = push<Vec<string>>(v_nested, inner);
    }
    asserteq(veclen<Vec<string>>(v_nested), 5, "v_nested len 5");
    let inner0 = get<Vec<string>>(v_nested, 0);
    assert(get<string>(inner0, 0) == "inner_a_0", "inner0[0] == inner_a_0");
    assert(get<string>(inner0, 1) == "inner_b_0", "inner0[1] == inner_b_0");
    drop<Vec<Vec<string>>>(v_nested);

    // 3. Deque<string> growth & ring wrap past initial capacity (8 items)
    let mut dq_str = dequeNew<string>();
    for (let mut i = 0; i < 15; i = i + 1) {
        dq_str = pushBack<string>(dq_str, $"back_{i}");
        dq_str = pushFront<string>(dq_str, $"front_{i}");
    }
    asserteq(deqlen<string>(dq_str), 30, "dq_str len 30");
    assert(deqget<string>(dq_str, 0) == "front_14", "dq_str front 0 == front_14");
    assert(deqget<string>(dq_str, 29) == "back_14", "dq_str back 29 == back_14");
    
    let opt_pfront = popFront<string>(dq_str);
    assert(opt_pfront.is_some, "popFront succeeded");
    assert(opt_pfront.value == "front_14", "popped front value correct");
    
    let opt_pback = popBack<string>(dq_str);
    assert(opt_pback.is_some, "popBack succeeded");
    assert(opt_pback.value == "back_14", "popped back value correct");
    
    drop<Deque<string>>(dq_str);

    // 4. Deque<Vec<string>> nested ownership
    let mut dq_vec = dequeNew<Vec<string>>();
    let mut row1 = vecNew<string>();
    row1 = push<string>(row1, "alpha");
    row1 = push<string>(row1, "beta");
    dq_vec = pushBack<Vec<string>>(dq_vec, row1);
    
    let mut row2 = vecNew<string>();
    row2 = push<string>(row2, "gamma");
    row2 = push<string>(row2, "delta");
    dq_vec = pushFront<Vec<string>>(dq_vec, row2);
    
    asserteq(deqlen<Vec<string>>(dq_vec), 2, "dq_vec len 2");
    let peek_front = deqget<Vec<string>>(dq_vec, 0);
    assert(get<string>(peek_front, 0) == "gamma", "dq_vec front row[0] == gamma");
    drop<Deque<Vec<string>>>(dq_vec);

    // 5. HashMap<string, Vec<string>> with multiple entries and rehash
    let mut m_deep = mapNew<string, Vec<string>>();
    for (let mut i = 0; i < 12; i = i + 1) {
        let mut list = vecNew<string>();
        list = push<string>(list, $"sub_{i}_0");
        list = push<string>(list, $"sub_{i}_1");
        m_deep = put<string, Vec<string>>(m_deep, $"key_{i}", list);
    }
    asserteq(maplen<string, Vec<string>>(m_deep), 12, "m_deep has 12 entries after rehash");
    let looked = lookup<string, Vec<string>>(m_deep, "key_5");
    assert(looked.is_some, "key_5 found");
    assert(get<string>(looked.value, 0) == "sub_5_0", "key_5 list[0] == sub_5_0");
    drop<HashMap<string, Vec<string>>>(m_deep);

    return 0;
}
"#;

    let check_out = run_sf_check("test_24_deep_nested_owning_string_collections", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_24_deep_nested_owning_string_collections", source);
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 25: Borrowed Iterators over Owning Collections & Cursor Deallocation
// -----------------------------------------------------------------------------
#[test]
fn test_25_borrowed_iterators_and_cursor_cleanup() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq};
><salivo.std.mem::{drop};
><salivo.std.collections::{
    Vec, vecNew, push, get, veclen, iter, next,
    Deque, dequeNew, pushBack, pushFront, deqlen, deqget, deqIter, deqNext,
    HashMap, mapNew, put, lookup, maplen, mapIter, mapNext
};

pub func main() -> int {
    // 1. Borrowed iteration over Vec<string>
    let mut v = vecNew<string>();
    v = push<string>(v, "hello");
    v = push<string>(v, "world");
    v = push<string>(v, "salivo");

    let it = iter<string>(v);
    let o1 = next<string>(it);
    assert(o1.is_some, "o1 is some");
    assert(o1.value == "hello", "o1 is hello");

    let o2 = next<string>(it);
    assert(o2.is_some, "o2 is some");
    assert(o2.value == "world", "o2 is world");

    let o3 = next<string>(it);
    assert(o3.is_some, "o3 is some");
    assert(o3.value == "salivo", "o3 is salivo");

    let o4 = next<string>(it);
    assert(!o4.is_some, "o4 is none");

    // Critical assertion: v must be completely intact and unconsumed!
    asserteq(veclen<string>(v), 3, "v length still 3 after iter");
    assert(get<string>(v, 0) == "hello", "v[0] still hello");
    assert(get<string>(v, 1) == "world", "v[1] still world");
    assert(get<string>(v, 2) == "salivo", "v[2] still salivo");
    drop<Vec<string>>(v);

    // 2. Borrowed iteration over Deque<string>
    let mut dq = dequeNew<string>();
    dq = pushBack<string>(dq, "first");
    dq = pushBack<string>(dq, "second");
    dq = pushFront<string>(dq, "zero");

    let dq_it = deqIter<string>(dq);
    let d1 = deqNext<string>(dq_it);
    assert(d1.is_some, "d1 is some");
    assert(d1.value == "zero", "d1 is zero");

    let d2 = deqNext<string>(dq_it);
    assert(d2.is_some, "d2 is some");
    assert(d2.value == "first", "d2 is first");

    let d3 = deqNext<string>(dq_it);
    assert(d3.is_some, "d3 is some");
    assert(d3.value == "second", "d3 is second");

    let d4 = deqNext<string>(dq_it);
    assert(!d4.is_some, "d4 is none");

    // dq must still be intact
    asserteq(deqlen<string>(dq), 3, "dq length still 3");
    assert(deqget<string>(dq, 0) == "zero", "dq[0] is zero");
    drop<Deque<string>>(dq);

    // 3. Borrowed iteration over HashMap<string, string>
    let mut m = mapNew<string, string>();
    m = put<string, string>(m, "k1", "v1");
    m = put<string, string>(m, "k2", "v2");

    let m_it = mapIter<string, string>(m);
    let m1 = mapNext<string, string>(m_it);
    assert(m1.is_some, "m1 is some");

    let m2 = mapNext<string, string>(m_it);
    assert(m2.is_some, "m2 is some");

    let m3 = mapNext<string, string>(m_it);
    assert(!m3.is_some, "m3 is none");

    // map must still be intact
    asserteq(maplen<string, string>(m), 2, "map length still 2");
    assert(lookup<string, string>(m, "k1").is_some, "k1 still in map");
    assert(lookup<string, string>(m, "k2").is_some, "k2 still in map");
    drop<HashMap<string, string>>(m);

    return 0;
}
"#;

    let check_out = run_sf_check("test_25_borrowed_iterators_and_cursor_cleanup", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_25_borrowed_iterators_and_cursor_cleanup", source);
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 26: mapEq Leak-Free Comparison & moveval Ownership Transfer
// -----------------------------------------------------------------------------
#[test]
fn test_26_map_eq_and_moveval_ownership() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq};
><salivo.std.mem::{drop, moveval};
><salivo.std.collections::{
    Vec, vecNew, push, get, veclen, take, pop, swapRemove,
    Deque, dequeNew, pushBack, pushFront, deqlen, popFront, popBack, deqget,
    HashMap, mapNew, put, lookup, maplen, mapTake, mapEq
};

pub func main() -> int {
    // 1. mapEq on HashMap<string, string> with matching and non-matching entries
    let mut m1 = mapNew<string, string>();
    m1 = put<string, string>(m1, "alpha", "val_alpha");
    m1 = put<string, string>(m1, "beta", "val_beta");
    m1 = put<string, string>(m1, "gamma", "val_gamma");

    let mut m2 = mapNew<string, string>();
    m2 = put<string, string>(m2, "gamma", "val_gamma");
    m2 = put<string, string>(m2, "alpha", "val_alpha");
    m2 = put<string, string>(m2, "beta", "val_beta");

    // Equal despite different insertion order
    assert(mapEq<string, string>(m1, m2), "m1 == m2");

    // Differing value
    let mut m3 = mapNew<string, string>();
    m3 = put<string, string>(m3, "alpha", "val_alpha");
    m3 = put<string, string>(m3, "beta", "DIFFERENT");
    m3 = put<string, string>(m3, "gamma", "val_gamma");
    assert(!mapEq<string, string>(m1, m3), "m1 != m3 (different value)");

    // Missing key
    let mut m4 = mapNew<string, string>();
    m4 = put<string, string>(m4, "alpha", "val_alpha");
    m4 = put<string, string>(m4, "beta", "val_beta");
    m4 = put<string, string>(m4, "delta", "val_gamma");
    assert(!mapEq<string, string>(m1, m4), "m1 != m4 (different key)");

    // Different length
    let mut m5 = mapNew<string, string>();
    m5 = put<string, string>(m5, "alpha", "val_alpha");
    m5 = put<string, string>(m5, "beta", "val_beta");
    assert(!mapEq<string, string>(m1, m5), "m1 != m5 (different length)");

    // Repeated mapEq in a loop to ensure leak-free operation
    for (let mut k = 0; k < 20; k = k + 1) {
        let is_eq = mapEq<string, string>(m1, m2);
        assert(is_eq, "loop m1 == m2");
    }

    drop<HashMap<string, string>>(m1);
    drop<HashMap<string, string>>(m2);
    drop<HashMap<string, string>>(m3);
    drop<HashMap<string, string>>(m4);
    drop<HashMap<string, string>>(m5);

    // 2. Vec moveval operations: take, pop, swapRemove
    let mut v = vecNew<string>();
    v = push<string>(v, "item0");
    v = push<string>(v, "item1");
    v = push<string>(v, "item2");
    v = push<string>(v, "item3");

    // Vec::take middle element
    let taken = take<string>(v, 1);
    assert(taken.is_some, "taken is some");
    assert(taken.value == "item1", "taken == item1");
    asserteq(veclen<string>(v), 3, "veclen after take is 3");
    assert(get<string>(v, 0) == "item0", "v[0] == item0");
    assert(get<string>(v, 1) == "item2", "v[1] == item2");
    assert(get<string>(v, 2) == "item3", "v[2] == item3");

    // Vec::swapRemove
    v = swapRemove<string>(v, 0);
    asserteq(veclen<string>(v), 2, "veclen after swapRemove is 2");
    assert(get<string>(v, 0) == "item3", "v[0] == item3 after swapRemove");
    assert(get<string>(v, 1) == "item2", "v[1] == item2 after swapRemove");

    // Vec::pop
    let popped = pop<string>(v);
    assert(popped.is_some, "popped is some");
    assert(popped.value == "item2", "popped == item2");
    asserteq(veclen<string>(v), 1, "veclen after pop is 1");
    assert(get<string>(v, 0) == "item3", "v[0] == item3 after pop");

    drop<Vec<string>>(v);

    // 3. Deque moveval operations: popFront, popBack
    let mut dq = dequeNew<string>();
    dq = pushBack<string>(dq, "d_first");
    dq = pushBack<string>(dq, "d_second");
    dq = pushFront<string>(dq, "d_zero");

    let pf = popFront<string>(dq);
    assert(pf.is_some, "pf is some");
    assert(pf.value == "d_zero", "pf == d_zero");
    asserteq(deqlen<string>(dq), 2, "deqlen after popFront is 2");

    let pb = popBack<string>(dq);
    assert(pb.is_some, "pb is some");
    assert(pb.value == "d_second", "pb == d_second");
    asserteq(deqlen<string>(dq), 1, "deqlen after popBack is 1");
    assert(deqget<string>(dq, 0) == "d_first", "dq[0] == d_first");

    drop<Deque<string>>(dq);

    // 4. HashMap mapTake
    let mut hm = mapNew<string, string>();
    hm = put<string, string>(hm, "tk1", "tv1");
    hm = put<string, string>(hm, "tk2", "tv2");

    let mt = mapTake<string, string>(hm, "tk1");
    assert(mt.is_some, "mt is some");
    assert(mt.value == "tv1", "mt == tv1");
    assert(!lookup<string, string>(hm, "tk1").is_some, "tk1 no longer in hm");
    assert(lookup<string, string>(hm, "tk2").is_some, "tk2 still in hm");

    drop<HashMap<string, string>>(hm);

    return 0;
}
"#;

    let check_out = run_sf_check("test_26_map_eq_and_moveval_ownership", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_26_map_eq_and_moveval_ownership", source);
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 27: Vec resize Owning Elements & HashMap Probe Drop Cleanup
// -----------------------------------------------------------------------------
#[test]
fn test_27_vec_resize_and_hashmap_probing_leaks() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq, Option};
><salivo.std.mem::{drop};
><salivo.std.collections::{
    Vec, vecNew, push, get, veclen, resize, iter, next,
    Deque, dequeNew, pushBack, deqIter, deqNext,
    HashMap, mapNew, put, lookup, has, delete, maplen, mapIter, mapNext,
    HashSet, setNew, add, member, setIter, setNext
};

pub func main() -> int {
    // 1. Vec resize with owning String (independent clones, no aliased double-free)
    let mut v = vecNew<string>();
    v = push<string>(v, "first_entry");
    v = resize<string>(v, 5, "default_fill");
    asserteq(veclen<string>(v), 5, "v length is 5 after resize");
    assert(get<string>(v, 0) == "first_entry", "v[0] is first_entry");
    assert(get<string>(v, 1) == "default_fill", "v[1] is default_fill");
    assert(get<string>(v, 2) == "default_fill", "v[2] is default_fill");
    assert(get<string>(v, 3) == "default_fill", "v[3] is default_fill");
    assert(get<string>(v, 4) == "default_fill", "v[4] is default_fill");

    // VecIterator sequential advancement verification
    let vit = iter<string>(v);
    let n0 = next<string>(vit);
    let n1 = next<string>(vit);
    let n2 = next<string>(vit);
    let n3 = next<string>(vit);
    let n4 = next<string>(vit);
    let n5 = next<string>(vit);
    assert(n0.is_some && n0.value == "first_entry", "n0 == first_entry");
    assert(n1.is_some && n1.value == "default_fill", "n1 == default_fill");
    assert(n2.is_some && n2.value == "default_fill", "n2 == default_fill");
    assert(n3.is_some && n3.value == "default_fill", "n3 == default_fill");
    assert(n4.is_some && n4.value == "default_fill", "n4 == default_fill");
    assert(!n5.is_some, "n5 exhausted");

    drop<Vec<string>>(v);

    // 2. HashMap probe paths with owning String keys (no leak of temporary clones)
    let mut hm = mapNew<string, string>();
    hm = put<string, string>(hm, "apple", "red");
    hm = put<string, string>(hm, "banana", "yellow");
    hm = put<string, string>(hm, "cherry", "darkred");
    hm = put<string, string>(hm, "date", "brown");

    // Probing non-existent keys (linear probe traverses multiple slots without leaking)
    for (let mut i = 0; i < 10; i = i + 1) {
        assert(!has<string, string>(hm, "elderberry"), "elderberry not in map");
        assert(!has<string, string>(hm, "fig"), "fig not in map");
        assert(!has<string, string>(hm, "grape"), "grape not in map");
        assert(!lookup<string, string>(hm, "nonexistent").is_some, "lookup none");
    }

    // In-place overwrite (existing key dropped and replaced)
    hm = put<string, string>(hm, "banana", "greenish-yellow");
    let ban_opt = lookup<string, string>(hm, "banana");
    assert(ban_opt.is_some, "banana found");
    assert(ban_opt.value == "greenish-yellow", "banana overwritten");

    // Sequential HashMap iterator
    let mit = mapIter<string, string>(hm);
    let m0 = mapNext<string, string>(mit);
    let m1 = mapNext<string, string>(mit);
    let m2 = mapNext<string, string>(mit);
    let m3 = mapNext<string, string>(mit);
    let m4 = mapNext<string, string>(mit);
    assert(m0.is_some, "m0 some");
    assert(m1.is_some, "m1 some");
    assert(m2.is_some, "m2 some");
    assert(m3.is_some, "m3 some");
    assert(!m4.is_some, "m4 exhausted");

    // Deletion
    hm = delete<string, string>(hm, "cherry");
    asserteq(maplen<string, string>(hm), 3, "maplen 3 after delete");
    assert(!has<string, string>(hm, "cherry"), "cherry deleted");

    drop<HashMap<string, string>>(hm);

    // 3. HashSet iteration
    let mut hs = setNew<string>();
    hs = add<string>(hs, "cat");
    hs = add<string>(hs, "dog");
    let sit = setIter<string>(hs);
    let s0 = setNext<string>(sit);
    let s1 = setNext<string>(sit);
    let s2 = setNext<string>(sit);
    assert(s0.is_some, "s0 some");
    assert(s1.is_some, "s1 some");
    assert(!s2.is_some, "s2 exhausted");
    assert(s0.value != s1.value, "s0 and s1 are distinct elements");

    drop<HashSet<string>>(hs);

    return 0;
}
"#;

    let check_out = run_sf_check("test_27_vec_resize_and_hashmap_probing_leaks", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_27_vec_resize_and_hashmap_probing_leaks", source);
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 28: Iterator Invalidation Compile-Time Rejection & NLL Acceptance
// -----------------------------------------------------------------------------
#[test]
fn test_28_iterator_invalidation_compile_time_rejection() {
    // 1. Rejection: Create iterator -> mutate/reallocate collection -> next(it)
    let invalid_vec_source = r#"
module main;
><salivo.std.collections::{Vec, vecNew, push, iter, next};

pub func main() -> int {
    let mut v = vecNew<int>();
    v = push<int>(v, 1);
    let it = iter<int>(v);
    v = push<int>(v, 2);
    let n = next<int>(it);
    return 0;
}
"#;
    let check_invalid_vec = run_sf_check("test_28_invalid_vec", invalid_vec_source);
    assert!(
        !check_invalid_vec.status.success(),
        "Expected compile failure for mutating Vec while borrowed by iterator"
    );
    let stderr_vec = String::from_utf8_lossy(&check_invalid_vec.stderr);
    assert!(
        stderr_vec.contains(
            "SEM076: cannot change collection 'v' while iterator 'it' over it is still used"
        ) && stderr_vec.contains("test_28_invalid_vec.sal:9:5)"),
        "Expected Lifetime violation error message, got: {}",
        stderr_vec
    );

    // 2. Rejection: HashMap mutation while borrowed by active iterator
    let invalid_map_source = r#"
module main;
><salivo.std.collections::{HashMap, mapNew, put, mapIter, mapNext};

pub func main() -> int {
    let mut m = mapNew<string, int>();
    m = put<string, int>(m, "a", 10);
    let it = mapIter<string, int>(m);
    m = put<string, int>(m, "b", 20);
    let opt = mapNext<string, int>(it);
    return 0;
}
"#;
    let check_invalid_map = run_sf_check("test_28_invalid_map", invalid_map_source);
    assert!(
        !check_invalid_map.status.success(),
        "Expected compile failure for mutating HashMap while borrowed by iterator"
    );
    let stderr_map = String::from_utf8_lossy(&check_invalid_map.stderr);
    assert!(
        stderr_map.contains(
            "SEM076: cannot change collection 'm' while iterator 'it' over it is still used"
        ) && stderr_map.contains("test_28_invalid_map.sal:9:5)"),
        "Expected Lifetime violation error message, got: {}",
        stderr_map
    );

    // 3. Acceptance (NLL): Iterator usage strictly precedes subsequent collection mutation
    let valid_nll_source = r#"
module main;
><salivo.std.core::{assert, asserteq, Option};
><salivo.std.collections::{Vec, vecNew, push, iter, next, veclen};

pub func main() -> int {
    let mut v = vecNew<int>();
    v = push<int>(v, 100);
    let it = iter<int>(v);
    let n0 = next<int>(it);
    assert(n0.is_some, "n0 is some");
    asserteq(n0.value, 100, "n0 value is 100");

    // it is never used again! Under NLL, mutating v here is completely safe and valid
    v = push<int>(v, 200);
    v = push<int>(v, 300);
    asserteq(veclen<int>(v), 3, "veclen 3 after NLL mutation");
    return 0;
}
"#;
    let check_valid = run_sf_check("test_28_valid_nll", valid_nll_source);
    assert!(
        check_valid.status.success(),
        "NLL check failed: {}",
        String::from_utf8_lossy(&check_valid.stderr)
    );

    let run_valid = run_sf_run("test_28_valid_nll", valid_nll_source);
    assert!(
        run_valid.status.success(),
        "NLL run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_valid.stderr),
        String::from_utf8_lossy(&run_valid.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 29: Deep Nested Vec<Vec<string>> Full Mutation Lifecycle Regression
// -----------------------------------------------------------------------------
#[test]
fn test_29_nested_vec_of_vec_string_full_mutation_lifecycle() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq, drop};
><salivo.std.collections::{Vec, vecNew, push, get, insert, remove, swapRemove, veclen};

pub func main() -> int {
    let mut outer = vecNew<Vec<string>>();

    // 1. Populate initial inner vectors
    let mut v0 = vecNew<string>();
    v0 = push<string>(v0, "v0_item0");
    v0 = push<string>(v0, "v0_item1");

    let mut v1 = vecNew<string>();
    v1 = push<string>(v1, "v1_item0");
    v1 = push<string>(v1, "v1_item1");
    v1 = push<string>(v1, "v1_item2");

    let mut v2 = vecNew<string>();
    v2 = push<string>(v2, "v2_item0");

    outer = push<Vec<string>>(outer, v0);
    outer = push<Vec<string>>(outer, v1);
    outer = push<Vec<string>>(outer, v2);
    asserteq(veclen<Vec<string>>(outer), 3, "initial outer len 3");

    // 2. Repeated growth: push 10 more inner vectors to trigger outer buffer reallocation
    for (let mut i = 0; i < 10; i = i + 1) {
        let mut vi = vecNew<string>();
        vi = push<string>(vi, $"nested_{i}_a");
        vi = push<string>(vi, $"nested_{i}_b");
        outer = push<Vec<string>>(outer, vi);
    }
    asserteq(veclen<Vec<string>>(outer), 13, "outer len 13 after growth");

    // Verify integrity of elements relocated during reallocation
    let check_v0 = get<Vec<string>>(outer, 0);
    assert(get<string>(check_v0, 0) == "v0_item0", "v0 item 0 intact");
    assert(get<string>(check_v0, 1) == "v0_item1", "v0 item 1 intact");
    let check_v1 = get<Vec<string>>(outer, 1);
    assert(get<string>(check_v1, 2) == "v1_item2", "v1 item 2 intact");

    // 3. Insert: insert new inner vector at index 2 (shifts subsequent inner vectors)
    let mut v_insert = vecNew<string>();
    v_insert = push<string>(v_insert, "inserted_x");
    v_insert = push<string>(v_insert, "inserted_y");
    outer = insert<Vec<string>>(outer, 2, v_insert);
    asserteq(veclen<Vec<string>>(outer), 14, "outer len 14 after insert");

    let at_2 = get<Vec<string>>(outer, 2);
    assert(get<string>(at_2, 0) == "inserted_x", "inserted vector at index 2");
    let at_3 = get<Vec<string>>(outer, 3);
    assert(get<string>(at_3, 0) == "v2_item0", "v2 shifted to index 3 intact");

    // 4. Remove: remove inner vector at index 1 (drops removed vector and shifts remaining)
    outer = remove<Vec<string>>(outer, 1);
    asserteq(veclen<Vec<string>>(outer), 13, "outer len 13 after remove");
    let at_1_after_rem = get<Vec<string>>(outer, 1);
    assert(get<string>(at_1_after_rem, 0) == "inserted_x", "inserted vector now at index 1");

    // 5. SwapRemove: swap-remove inner vector at index 0 with last element
    let last_len = veclen<Vec<string>>(outer);
    let expected_last_item = get<string>(get<Vec<string>>(outer, last_len - 1), 0);
    outer = swapRemove<Vec<string>>(outer, 0);
    asserteq(veclen<Vec<string>>(outer), 12, "outer len 12 after swapRemove");
    let at_0_after_swap = get<Vec<string>>(outer, 0);
    assert(get<string>(at_0_after_swap, 0) == expected_last_item, "swapped vector at index 0 intact");

    // 6. Final clean drop of entire nested structure
    drop<Vec<Vec<string>>>(outer);

    return 0;
}
"#;

    let check_out = run_sf_check("test_29_nested_vec_lifecycle", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_29_nested_vec_lifecycle", source);
    assert!(
        run_out.status.success(),
        "Run failed:\nSTDERR: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}
