# Salivo: ML and Database Additions Plan

> **Status:** Proposed, except 1.1 and 1.2, which are built in part (`std/tensor.sal`, f64 only, 2026-11-02). Everything else below does not exist in `std/` yet.
> **Compiler of record:** Stage 3 (`compiler/stage3/`). Rust crates are dev-only.
> **Backends:** LLVM by default, Kiln (`SALIVO_BACKEND=kiln`) where it applies.

---

## 0. Current State

| Area | Have (`std/`) | Missing |
| :--- | :--- | :--- |
| Data formats | `json`, `csv`, `ini`, `encoding`, `compress` | safetensors, GGUF, npy |
| Numerics | `math`, `stats`, `random`, `collections` | n-dim tensor, matmul, broadcasting; language has no f32/f16/bf16 types |
| ML | none | autograd, optimizers, losses, layers, tokenizer, dataset loader, GPU backend |
| Database | `db` (sqlite, postgres, mysql), `mongo` | migrations, typed row mapping, query builder, Redis, vector search, full-text search, embedded KV store |

---

## 1. ML Track

### 1.1 Tensor core (`std/tensor.sal`) — P0
- `Tensor` = shape + strides + dtype + owned buffer (`alloc`/`dealloc`, RAII via `Drop`).
- dtypes first: `f64`, `i64`, `u8` (the types the language has today).
- `f32`, `f16`, `bf16` are **blocked**: the language and `std/` have no such types (checked 2026-11-02). They need a language and type-system change (lexer, semantic analyzer, HIR, both backends) before tensors can use them. Track as open decision 5.1.
- Ops: elementwise (`+ - * /`), reductions (`sum`, `mean`, `max`), reshape, transpose, slice, broadcasting.
- Gate: element-wise and reduction results equal NumPy on fixture arrays.

### 1.2 CPU matmul (`std/tensor.sal`) — P0
- Naive triple loop first, then blocked/tiled.
- f64 only for now. Kiln vectorizes f64 and byte lanes (D7.12-D7.14); f32 lanes were skipped (no f32 type, D7.14). f64 matmul measured 1.01-1.07x of LLVM there.
- Kiln work is on hold (CUDA pivot). Default to the LLVM backend; Kiln speedups are a bonus, not a requirement.
- Gate: matches reference within 1e-9 for f64; bench vs NumPy/OpenBLAS on same CPU.

### 1.1a State of `std/tensor.sal` (2026-11-02)
- **Built:** `Tensor` (row-major, 64-byte aligned buffer, `Drop`), `tensorZeros`, `tensorFull`, `tensorFrom`, `tensorRank`, `tensorSize`, `tensorDim`, `tensorOffset`, `tensorAt`, `tensorSetAt`, `tensorAdd`, `tensorSub`, `tensorMul`, `tensorDiv`, `tensorScale`, `tensorSum`, `tensorMean`, `tensorMax`, `tensorMin`, `tensorReshape`, `tensorTranspose` (rank 2), `tensorMatmul` (rank 2, i-k-j).
- **Test:** `tests/stdlib/tensor_test.sal`, hand-computed values plus a leak check through `activeAllocations`.
- **Measured:** 512 x 512 `tensorMatmul` with `--opt-level aggressive --native`: LLVM 14 ms, Kiln 15 ms, against 13 ms for the raw-buffer `scratch/bench_fair/07_matmul.sal`.
- **Not built yet:** broadcasting, strides and views (every operation copies), N-d transpose, axis reductions, `i64`/`u8` dtypes, zero-size dimensions, blocked matmul, the NumPy fixture gate.
- **Writing `std/` loops:** copy `t.data` and `t.size` into locals before the loop. Reading the field per iteration stops vectorizing: 512 x 512 matmul took 61 ms that way on LLVM.
- **Compiler findings:**
  - A struct literal with a `get_field` operand (`rank: a.rank`) is treated as not owned, so its result is never dropped. `tnLike` uses locals to avoid it. Fixing `returnsOwnedValue` (`compiler/stage3/mir.sal`) for non-drop fields would remove the trap.
  - A discarded call result of a `Drop` struct (`mk();` as a statement) leaks. This is general, not tensor-specific: always bind the result.
  - Kiln hung on two-load f64 loops (`r[i] = a[i] + b[i]`), so `tensorAdd`, `tensorSub`, `tensorMul` and `tensorDiv` could not build on Kiln. Fixed in the tree (D7.29b) but not installed yet; `SALIVO_KILN_VEC=0` avoids it until then.

### 1.3 Autograd (`std/autograd.sal`) — P1
- Tape records ops; `backward()` walks tape in reverse.
- Each op stores its gradient rule.
- Gate: gradient check (finite differences) on every op, tolerance 1e-4.

### 1.4 Layers and losses (`std/nn.sal`) — P1
- `Linear`, `RmsNorm`, `Embedding`, `SwiGLU`, `CausalAttention`.
- Losses: `crossEntropy`, `mse`.
- Gate: tiny model overfits a 100-sample set to loss < 0.01.

### 1.5 Optimizers (`std/optim.sal`) — P1
- `sgd`, `adamw` (decoupled weight decay).
- Gate: matches PyTorch step-by-step on fixture params.

### 1.6 Model I/O (`std/safetensors.sal`) — P1
- Read and write `.safetensors` (JSON header + raw buffer).
- Gate: round trip bit-identical; loads a file written by Python `safetensors`.

### 1.7 Tokenizer (`std/tokenizer.sal`) — P2
- Byte-level BPE: train, encode, decode.
- Gate: encode/decode round trip on UTF-8 corpus; matches `tiktoken`-style reference IDs on fixtures.

### 1.8 Dataset loader (`std/data.sal`) — P2
- Memory-mapped binary token file, shuffled batches, prefetch on a task.
- Gate: no per-batch allocation after warm-up; throughput target set after 1.1 bench.

### 1.9 GPU backend — P3 (after CPU path is green)
- See `docs/SALIVO_LLM_NATIVE_CUDA_MASTER_PLAN.md`. Decision pending: CUDA as backend (not library) in compiler, ML as separate repo.

### 1.10 Separate ML repo — decision pending
- Recommended: ML library in its own repo, depends on Salivo via `spm`. Name TBD.

---

## 2. Database Track

### 2.1 Migrations (`std/db_migrate.sal`) — P0
- Versioned SQL files `migrations/NNNN_name.up.sql` / `.down.sql`.
- Table `schema_migrations(version, applied_at)`.
- Library first: `migrateUp(db, dir)`, `migrateDown(db, dir)`, `migrateStatus(db, dir)`. A `spm db ...` subcommand is a later, separate design (spm is a Rust-crate CLI; subcommands are not designed yet).
- Gate: apply, rollback, re-apply on sqlite, postgres, mysql gives identical schema dump.

### 2.2 Typed row mapping (`std/db.sal` extension) — P0
- Map a `struct` to a row: `rowAs<User>(row)`.
- Compile-time field check against declared column list.
- Gate: wrong field type is a compile error, not runtime panic.

### 2.3 Query builder (`std/query.sal`) — P1
- Builds parameterized SQL only. Never string-concatenates values.
- `select`, `where`, `join`, `orderBy`, `limit`, `insert`, `update`, `delete`.
- Gate: every builder output uses `dbQueryArgs` placeholders; fuzz test rejects raw injection.

### 2.4 Redis client (`std/redis.sal`) — P1
- RESP2 over `salivo.std.net`. Commands: `get`, `set`, `del`, `expire`, `incr`, `hget`, `hset`, pub/sub.
- Gate: passes Redis test suite subset against real `redis-server`.

### 2.5 Vector search (`std/vector.sal`) — P2
- `vecIndexNew`, `vecAdd`, `vecSearch(k)`: brute-force cosine first, HNSW later.
- pgvector support via `db` when postgres URL.
- Gate (provisional target, set after measuring): recall@10 vs brute force on 100k vectors (HNSW stage).

### 2.6 Full-text search (`std/fts.sal`) — P2
- Inverted index: tokenize, lowercase, stem (English), TF-IDF rank.
- Gate: top-10 matches a reference implementation on fixture corpus.

### 2.7 Embedded KV store (`std/kv.sal`) — P2
- Single-file, no server. B-tree or LSM. ACID with write-ahead log.
- Gate: crash test (kill -9 mid-write) recovers all committed keys; no torn writes.

---

## 3. Cross-Cutting

- **Drop everywhere:** every handle (`Tensor`, `Db`, `Redis`, `KvStore`) implements `Drop`.
- **Errors:** `Result<T, E>` with `?`. No panics on I/O.
- **Tests:** each module gets `tests/std_<name>.sal`. Full suite gate before merge: `cargo test -p salivo_cli`.
- **Docs:** add each module to `docs/` and the book build (`scratch/build_docs.py`).
- **Binary size:** record the size of a hello-world with `std.tensor` imported; set a limit after measuring (no limit assumed now).
- **Compiler rules:** code under `std/` follows the language rules (PascalCase type names without underscores, `><` imports). Rules that apply only to `compiler/stage3/` (no `match` on `Result`, no `$"..."`) do not bind `std/`; confirm by building one module before assuming.

---

## 4. Order

1. Tensor core (1.1) + CPU matmul (1.2). Measurable, no external deps.
2. Migrations (2.1) + typed rows (2.2). Unblocks real apps.
3. Autograd (1.3) + layers (1.4) + optimizers (1.5).
4. safetensors (1.6). Enables interop.
5. Query builder (2.3), Redis (2.4).
6. Tokenizer (1.7), data loader (1.8).
7. Vector (2.5), FTS (2.6), KV (2.7).
8. GPU backend (1.9), ML repo (1.10). After CPU path is gated.

---

## 5. Open Decisions

- 5.1 `f32` / `f16` / `bf16` language support. Blocks fast ML dtypes and Kiln f32 lanes. Needs a language-level plan before tensor dtypes beyond f64.
- ML library: own repo name? (see `docs/SALIVO_LLM_NATIVE_CUDA_MASTER_PLAN.md`)
- CUDA: compiler backend vs library. Recommend backend.
- Redis: own package or `std`? Recommend `std`, it is small.
- KV store: B-tree or LSM? Recommend B-tree for read-heavy first.
