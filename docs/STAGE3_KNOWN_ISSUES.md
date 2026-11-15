# Stage 3 Known Issues

This page tracks known bugs in the Stage 3 self-hosted compiler and its bootstrap gates, and which of them are fixed. Each fix was checked by running programs through the Stage 3 compiler C2 (the Stage 3 compiler built by itself). A fix counts only if C2 still rebuilds itself bit-for-bit.

Last verified: 2026-09-17.

**Status:** all issues below are fixed except the remaining limitations listed at the end.

## Summary

| # | Issue | Status |
|---|---|---|
| 1 | Host compiler (C0) miscompiles `a && (b \|\| c)`, `x < veclen<T>(v)`, and loop reassignment | Fixed |
| 2 | `std` `mapTake` does not lower `maplen` | Fixed |
| 3 | Freeze tests rewrite tracked manifests; `test_05` depends on test order | Fixed |
| 4 | `$"..."` interpolation prints `{x}` literally | Fixed |
| 5 | Map/set keys compared by guessing whether a value is a pointer | Fixed |
| 6 | Memory leaks in collections, Options and iterators | Fixed, with one deliberate exception |
| 7 | Gates G10, G11 and G12 were text searches | Fixed |
| 8 | Broken `SALIVO_RT_OBJ` link path | Fixed |
| 9 | A user function hiding a builtin gives a confusing error | Fixed |
| 10 | C2 crashed on startup (regression found while checking #6) | Fixed |
| 11 | `mapEq` ignored the key type | Fixed |
| 12 | Enum variants resolved to the wrong numbers | Fixed |
| 13 | `Result<T, E>` objects had no destructor | Fixed |
| 14 | G10 checked sizes but not alignments | Fixed |
| 15 | G14 bundle: hardcoded timestamp, no C3/TOML, packed before the freeze | Fixed |
| 16 | G2 named "sources compile" but only checks the tree exists | Renamed |
| 17 | Stale `salivoc_gen2/3.exe` in the repo root | Removed |
| 18 | Views returned by user functions leaked their collection | Fixed |
| 19 | Stage 3 `set` did not destroy the replaced element | Fixed |
| 20 | Hardcoded enum and field-offset tables in the parser | Removed |
| 21 | Interpolation temporaries never freed | Fixed |
| 22 | SSA optimizer passes unsound for Stage 3 SSA, and not in the module list | Rewritten and wired in |
| 23 | Output binaries linked with `clang -O0` | Now `-O2` |
| 24 | Int operands of float math bitcast instead of converted | Fixed |
| 25 | C-style parameters (`func f(int n)`) and `intstr` rejected | Supported |
| 26 | Float literals parsed with `strtod` at every use | Hoisted to the entry block |
| 27 | Host `sf`: a user function named `allocate` became the allocation intrinsic | Fixed |
| 28 | Out-of-range `get`/`set` returned 0 or silently did nothing | Now panics (matches std) |
| 29 | G12 import audit not recursive (missed `optimizer/`) | Fixed |
| 30 | G13 clean bootstrap did not clear ThinLTO cache | Fixed |
| 31 | G14 only checked archive size, not contents | Now re-opens and verifies members |
| 32 | `size_of`/`align_of` came from a parser table (user structs = 8, align always 8) | Folded in `lowerToHir` from the semantic StructDef layout; G10 probes user structs |
| 33 | Freeze tests rewrote the real manifest (`SOURCE_DATE_EPOCH=1700000000` left a 2023 freeze time) | Tests freeze private copies via `SALIVO_MANIFEST_PATH`; every gate uses that one manifest pair |
| 34 | G16 read only 3 documents | Reads every root `*.md` and `docs/**`, and rejects stale C2/C3 hashes |
| 35 | G14 swallowed write errors and only checked member names | Write errors fail the gate; C2/C3 members must hash to the run's SHA, other members must be byte-identical to their sources |
| 36 | G13 only rebuilt C2 from the existing C1 | Clean C0 -> C1 -> C2 -> C3 chain; clean C2 = clean C3 = main-chain C2 |
| 37 | `test_09` only ran C1/C2/C3, `test_12` only read manifest numbers | `test_09` compiles one program with C0-C3 and compares exit code/stdout/stderr; `test_12` mutates the ABI evidence and requires the freeze to fail without touching the manifest |
| 38 | `SsaProgram.instructions` was filled only for programs with 10 or fewer functions | Always empty; `functions[*].instructions` is the only store and `instruction_count` is their exact sum |
| 39 | Binary search over instruction ids relied on an unenforced ordering invariant | The backend panics if ids are not strictly ascending in any function |
| 40 | G16 accepted status documents that contradicted a FROZEN manifest | The manifest is authoritative: any freeze-related line whose explicit state disagrees with it fails G16 |
| 41 | Dead ~500-line `resolveMemberOffset` field-offset table remained in `parser.sal` | Deleted; field layout comes only from the semantic `StructDef`/`FieldDef` |
| 42 | `bootstrapCompiler` checked and reported a fixed 11/11 modules | Checks every entry of the compiled inventory (17 files) and names any missing module |
| 43 | Module exports were never recorded; any symbol of an imported compiler module was visible | Each module's `pub` declarations are recorded; importing a non-`pub` symbol from another graph module is a compile error. The unused `exported_symbols` field is removed |
| 44 | C2/C3 binaries lived only in ignored `target/bootstrap/` | `sf bootstrap --freeze` publishes the verified bundle and its SHA-256 to `release/` beside the frozen manifest |

## Details

### 1. Host compiler bugs

Fixed in `crates/salivo_ir` and `crates/salivo_frontend`.

- `a && (b || c)` no longer fails with "Phi uses undefined variable".
- `i < veclen<int>(v)` now parses correctly.
- Loop reassignment no longer miscompiles.

### 2. `mapTake` length

`maplen` in `std/collections.sal` now counts only occupied buckets. After taking the only key, the length is 0.

### 3. Freeze tests

- `ManifestRestorer` in the freeze suite restores both manifests after each test.
- `test_05` no longer needs a frozen manifest. It requires:
  - gates G1–G7 all reported and passing in the freeze report;
  - C1, C2 and C3 present and non-empty;
  - C2 and C3 byte-identical.

### 4. String interpolation

Stage 3 now converts interpolated values according to their type. For example, `$"n={n}"` with `n = 42` produces `n=42`. The runtime `strConcat` no longer guesses whether a value is a pointer or an integer.

### 5. Map and set key comparison

Each map and set operation now uses the comparison for its key type:

- `int` keys: compared by value.
- `string` keys: compared with `strcmp`.
- `String` keys: compared by text.

The 65536 / 4 GB pointer threshold is gone. Verified cases:

- `HashMap<int, int>` with keys 8 and 5,000,000,000;
- a `String` key found by a different object with the same text;
- `HashSet<int>`.

### 6. Memory leaks

**Borrowed views.** `get`, `lookup` and field access are tracked as views of their owners. The owner is destroyed at scope exit unless a view escapes. A view escapes when it is returned, stored, or assigned to a binding in an outer scope; in that case the owner is left alive.

**Discarded elements.** Elements a collection call throws away are destroyed:

- `remove`, `swapRemove`, `truncate` and `clear` destroy the removed elements;
- `put` on an existing key destroys the replaced value and the passed-in key;
- `delete` destroys the stored key and value;
- `mapTake` destroys the stored key.

**Options and iterators.** The objects returned by `lookup`, `vecIter`/`deqIter`/`mapIter`/`setIter` and the `*Next` functions are destroyed. The elements they refer to are not.

**`resize`.** Calling `resize` with an element type that owns resources is now a compile error (SEM021). Growing would put the same fill value into every new slot.

Gate G9 checks all of these against allocation counts. A deliberately leaking variant of its program fails the gate.

### 7. Gates G10, G11 and G12

- **G10:** reads the layout sizes from both the JSON and TOML manifests and requires them to match. It then generates a `size_of` test program from those sizes, compiles it with C2, and runs it.
- **G11:** C2 compiles and runs a test program that checks allocation tracking, `writeStr`/`readStr` round-trip, `pathExists` and `removeFile`. The old C probe linked against the Rust backend's runtime, which Stage 3 does not use.
- **G12:** C2's IR must declare exactly the external C symbols listed under `stage3_host_boundary` in both manifests. C2's link command may use only the declared tool and libraries. Imports must stay within `salivo.std.*` and `compiler.stage3.*`.

### 10. C2 startup crash

The first fix for #6 kept owners alive under every borrowed result. That included results of ordinary function calls, which can store the handles they receive. As a result, `builtinStructDefs` freed vectors it had just stored, and C2 crashed in `findFieldDefIndex`.

Only element and field views keep their owner alive now. Other borrowed results release their sources, as they did before. The MIR ownership rules also recognise the per-key-type runtime names such as `salivo_map_put_str`.

### 11. `mapEq`

`mapEq` looked up keys with the integer comparison even for string keys, so equal `HashMap<string, string>` maps compared unequal. There is now one equality function for each key-type and value-type combination.

### 12. Enum variants

Stage 3 used a hardcoded table of enum variant numbers:

- `OwnedOption` and `OwnedIterator` were missing, so iterators got the Option destructor.
- `DiagnosticSeverity` listed `Info`/`Hint` instead of `Note`/`Help`.
- Any enum not in the table resolved to `0`, so every enum in a user program compared equal.

Variant numbers now come from the `enum` declaration in the file being compiled. The table remains only for compiler enums declared in other modules. An unknown variant is a compile error (SEM022).

### 13–17. Review fixes

- **Result:** `Result` is a drop type with an `OwnedResult` destructor: it destroys only the active arm (`value` when `is_ok`, else `error`), then frees the 24-byte object. G9 checks that a `readStr` Result is freed.
- **G10:** also checks `align_of<T>()` against `align_bytes` from both manifests.
- **G14:** the timestamp comes from the same source as the freeze time. The bundle now includes C3, the TOML manifest and the release manifest. After G15 freezes, the bundle is rebuilt with status `FROZEN`.
- **G2:** renamed "Stage-3 source tree present"; G3 does the real compile.
- **Stale binaries:** the untracked root `salivoc_gen2.exe`/`salivoc_gen3.exe` from 2026-09-05 were removed. The real C2/C3 are generated in `target/bootstrap/`.
- **`STAGE_35_4_VERIFICATION.md`:** now points to the manifest for the freeze status instead of saying "pending".

### 18–21. Former limitations, now fixed

- **Views returned by user functions:** before lowering, MIR finds functions whose every `return` is a parameter, a `get`/`lookup`/field view, or a local bound to one, and whose body stores nothing (no insertions, struct literals, field writes or user calls). A call to such a function is a view: the caller keeps ownership of the argument and destroys it once. Any other call still releases its arguments, which leaks but never double-frees.
- **Stage 3 `set`:** `set<T>(v, i, x)` destroys the replaced element when `T` owns resources, unless it is the same handle.
- **Parser tables:** the enum discriminant table and the ~500-line struct-field offset table (`resolveMemberOffset`) are deleted. Enum variants resolve from `enum` declarations: module builds append every module's enum tokens after `Eof`. Field accesses resolve by name in the backend; the index is used only by struct literals, which set fields by position.
- **Interpolation buffers:** a formatted `int`/`float` or an intermediate concat result is freed right after the concat that consumes it, when that concat is its only use in the same block. `$"a{n}b{n}c"` now leaves one allocation: the final string.

### 22–27. Optimizer and benchmark fixes

- **SSA optimizer (`compiler/stage3/optimizer/`):** the passes were written against assumptions that do not hold for Stage 3 SSA. Dead code elimination never kept `set_field` or the object operand in `dest_var`, and parsed call arguments (`%v_12, %v_13`) as `12,13,`, so it would delete field writes and call arguments. CSE merged `str_concat`, which allocates and is freed after one use. LICM hoisted into the entry block with no dominance check. All passes now share one operand model in `optimizer_verifier.sal` that mirrors the backend: an operand is a value only inside `[first id, own id)`, and `const`, `alloca`, field indices, branches and non-register returns hold literals. The pipeline runs per function: constant folding (integer-typed operations with known operands only; division by 0 or -1 stays at runtime), CSE within a block, copy propagation, then dead code elimination of pure instructions. Binding loads stay because the backend reads them for slot types. LICM was later restored (`optimizer/licm.sal`: only non-trapping integer operations whose operands are defined outside a natural loop move, into the loop's single-entry preheader) and runs by default (`SALIVO_OPT_PASSES` defaults to `sccp,gvn,licm,bsr,nsw`); the old `continue;` loop panic (BUG_REPORT_STAGE36_4_LICM_PANIC.md) no longer reproduces. `verifyOptimizedSsa` fails the build if an optimized function reads a removed instruction.
- **`-O2`:** emitted programs, and C2/C3, now link with `clang -O2`. C2 and C3 remain bit-identical.
- **Float math:** `emitDoubleOperand` bitcast i64 operands to double, so `y * 0.5` with an `int` `y` read its bits as a denormal. Integer operands now use `sitofp` (`uitofp` below 64 bits), and a comparison with a float operand is a float comparison. Mandelbrot now prints 1653202, which matches Python and the host (it was 2250000).
- **Parser:** a parameter written as `Type name` was read as two parameters. `fib.sal` and `ackermann.sal` now compile, and `intstr` maps to the runtime integer formatter.
- **Float literal cost:** each literal called `strtod` where it was used, inside loops too. Literals are now materialized once in the entry block: mandelbrot went from 2087 ms to 155 ms (host: 140 ms).
- **Host `allocate` shadowing:** the host backend treated any call named `allocate` as the raw allocation intrinsic, so the benchmarks' own `allocate(words) -> Vec<int>` returned garbage (`Vec::set index out of bounds` in image_blur and rle_compress, no output in matmul). The intrinsic now applies only to the std contract: two arguments and an integer result.

## Remaining limitations

- **Final string values are never freed.** Stage 3 `string` (C string) results of `+`, `$"..."` and `strConcat` have no owner, so the final result of each concat stays allocated. This is an intentional Stage 3 design limitation: C strings are unmanaged primitives without RAII tracking.
- **Returned views through storing functions still leak.** A function that returns a view and also stores something is treated as a storing call: its arguments are released (leaked) rather than risk a double free. This is a conservative ownership strategy that prevents unsound double-frees at the cost of potential leaks.

### 28–31. Gate and bounds check fixes

- **Bounds checks:** Out-of-range `get` and `set` now call `puts`/`exit(1)` with a descriptive error message, matching the `std/collections.sal` panic contract. The previous behaviour returned 0 or silently did nothing.
- **G12:** Import audit now uses recursive `list_stage3_sources()` traversal, covering `compiler/stage3/optimizer/*.sal` and any future subdirectories.
- **G13:** Clean bootstrap now clears `target/ltocache` before rebuilding, ensuring no stale ThinLTO cache modules influence the result.
- **G14:** After creating the release archive, G14 re-opens it and verifies that all required members (`bin/salivoc_gen2`, `bin/salivoc_gen3`, both manifests, runtime, std) are present.

## Verification evidence

- **Bootstrap:** the authoritative freeze evidence is `[freeze_evidence.<target triple>]` in `STAGE_3_MANIFEST.toml` / `STAGE_3_MANIFEST.json` (C2 SHA, C3 SHA, source and runtime fingerprints, freeze time). Evidence is recorded per target because PE, ELF and Mach-O binaries never share a hash: each tier-1 target is certified on its own host, G15 validates only the entry for the target it runs on and fails closed when that entry is absent, and a freeze run leaves every other target's entry untouched. Hashes are not copied into documents, because G16 fails on any C2/C3 hash in `*.md` or `docs/**` that differs from the current run. `sf bootstrap --freeze` republishes `target/bootstrap/salivo_stage3_release_bundle.tar.gz` (and copies it to the tracked `release/` with a `.sha256`) with the frozen manifests, C2, C3, runtime and std as one set. G14 re-verifies that set by hash and byte comparison.
- **Freeze suite:** `cargo test -p salivo_cli --test stage_35_4_bootstrap_freeze_suite` passed 27/27. The manifests were byte-identical before and after the run.
- **Workspace:** `cargo test --workspace` passed all 47 test binaries with 0 failures.
