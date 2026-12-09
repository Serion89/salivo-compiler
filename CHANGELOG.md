# Changelog

## 1.1.29

The 1.1 line: Kiln, Salivo's own native code generator, ships in every installer.

### Kiln (`SALIVO_BACKEND=kiln`)
- Builds Windows x64 (PE), Linux x86-64 and arm64 (ELF, static musl) and macOS arm64 (Mach-O, ad-hoc signed) executables without LLVM: its own optimizer, register allocator, instruction selection, object writers and linkers.
- Optimizer work since 1.0: register value classes, division by constants (magic multiply, hoisted out of loops), an i64 lane vectorizer, guarded-store if-conversion, argmin/argmax loops, 32-bit narrowing of 64-bit arithmetic whose upper half is unused, float literals folded at compile time.
- Capability policies (`SALIVO_DENY`, `SALIVO_CAP_MANIFEST`), the resource Ledger and the machine-code certificate (`SALIVO_BUDGET`, `SALIVO_CERTIFY`) work on every Kiln target.

### Breaking Changes
- **Immutable `let` enforcement (DR.1):** Plain `let` bindings are now immutable; user programs that reassign or compound-assign (`=`, `+=`, `-=`, etc.) a plain `let` variable (including rebinding a `Vec` with `v = push<T>(v, val)`) must add `mut` (`let mut x`). Struct field writes (`p.x = 1`), collection element/mutator calls, `global let`, and inner-block shadowing remain allowed.
- **Field writes through a plain `let` are rejected** (`let p = Point { ... }; p.x = 1;`): declare it `let mut`.
- **A struct literal must set every field**, and an enum may not declare the same variant twice.
- **Shift amounts are masked by 63** on both backends (`x << 64` is `x << 0`).
- **Every NaN prints `nan`** (no more `-nan(ind)` on Windows).
- **A stack overflow exits with code 134 and a message** instead of a bare access violation.

### Fixed
- Generic functions whose type parameters share names with the struct they build (`swap<A, B>` returning `Pair<B, A>`).
- Fields of a generic struct instance keep their type in the self-hosted compiler (`Box<int>`'s `value` is an `int`, not `Any`).
- A discarded call result (`f(x);`, `let _ = f(x);`) is dropped at the end of the statement.
- `Vec` `remove`, `insert` and `swapRemove` with an out-of-range index panic with a message instead of corrupting memory.
- `:slice` clamps out-of-range bounds; `%` on floats; float unary minus; exact `round`; accurate `sin` and `cos` for large arguments; full-length float text; `BinaryHeap` drains completely; `spawnwith(f, 0)`; `close` on a channel; `\u{...}` and `{{ }}` in template strings.
- `sf build` / `spm build` / `spm run` on a package rebuild when any module changes, not only `src/main.sal`; also when a dependency, the standard library, the compiler or a build setting changes.
- Kiln executables are marked executable on macOS and Linux.
- Runtime strings returned by several file, graphics and network calls are no longer leaked.
