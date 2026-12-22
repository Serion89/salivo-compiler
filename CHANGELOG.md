# Changelog

## 1.2.31

Salivo's tools are now written in Salivo, `sf` checks programs with the self-hosted compiler alone, and functions can promise not to panic.

### New
- **`total func`:** a function marked `total` is a compile error if any path in it can panic. Int `+ - * / %`, `get`, `panic`, `unwrap` and calls to functions that are not total are rejected, with a message that names the replacement (`checkedAdd`, `tryGet`, `unwrapOr`, ...). Running out of memory and loops that never end are outside the promise.
- **The tools are Salivo programs:** `sf`, `spm`, `salivofmt`, `salivolint`, `salivodoc` and `salivo-lsp`. The macOS SDK no longer needs Homebrew's `llvm@16` (building for `wasm32` on a Mac still needs an LLVM with a WebAssembly target).
- **One front end:** `sf build`, `sf run` and `sf check` report every error of the self-hosted compiler, with file, line and column, also inside packages.
- Std: `tryGet`, `checkedDiv`, `checkedRem`, `wrappingAdd`, `wrappingSub`, `wrappingMul`, `salivo.std.toml`, `salivo.std.jsonrpc`.

### Fixed
- **Struct literals with fields in another order than declared** (`P { s: "a", n: 1 }` for `struct P { n: int, s: string }`) stored the values in the wrong fields and could crash.
- **A value stored in a vector, struct or Option and read again after that object was gone** gave wrong results, for example a `Vec` put into a struct inside a loop.
- **Types named like a generic parameter** (`struct T`, `enum E`) crashed or did not compile next to the standard collections.
- `match` inside a `match` arm did not compile; a pattern name could be mixed up with a struct field or an inner variable of the same name.
- `o = none<string>()` was rejected; `p = some<A>(..)` followed by `p.value.a` did not compile; methods on an Option's payload (`o.value.name()`) were not found.
- An Option that received a `lookup` result freed the map's value.
- **Memory leaks:** none of the 125 test programs that can be measured leaks, on either backend. Results passed straight into another call, values built with `push(vecNew<T>(), x)`, struct fields that are replaced, and Options written without type arguments are freed.
- **A vector stored in another vector next to itself** (`v = push<Vec<string>>(v, get<Vec<string>>(v, 0))`), a saved struct field written back in a loop, and a parameter assigned to itself and then stored in an Option or Result were freed too early.
- A parameter that receives a new value owns it, and a second name for a vector may grow it: neither leaks.
- **`spm run` and `spm build` on a new project** could leave an empty program: copying a file onto itself emptied it. Empty programs in the cache are ignored, and a failed copy is reported.
- Kiln: moving an instruction out of nested loops no longer doubles the code for every nested loop.
- `salivofmt` and `salivolint` read large files without copying the source for every token (a 123 KB file: 1340 ms to 36 ms for the formatter, 1148 ms to 35 ms for the linter).
- Compiling the compiler itself needs 2.2 GB instead of 7.5 GB.
- **The shipped tools run on every x86-64 CPU.** Earlier packages were tuned to the CPU of the build machine and could stop with "Illegal instruction" on an older one.
- **`sf run` and `sf build` on arm64 Linux** failed with clang older than 15 (`-march=native` is not supported there).
- **`--deny net` (Kiln, Windows)** let programs with network calls through when Windows lists the call by number: every Winsock import now counts as `net`, and an unnamed import is refused under any `--deny` policy.
- `let x = get(v, 0)` without a type passed `sf check` and failed to build: the element type is inferred from the declaration of `v`, otherwise `sf check` reports it.

### Changed
- A directory without `salivo.toml` is an error that names the fix; earlier versions built it with the old pipeline.
- `sf bootstrap --seed rust` no longer works: the bootstrap starts from a Stage 3 compiler.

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
