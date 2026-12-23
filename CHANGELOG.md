# Changelog

## 1.2.32

### Fixed
- **Globals and locals with the same name:** a parameter, local variable or pattern name that is also the name of a `global let` now hides the global inside its scope. Before, the program did not compile or changed the global.
- **Globals of every type:** a `global let` can hold a struct, an Option, a Result, a string, a vector or a map. It keeps its value, its old value is freed when it is replaced, and its fields can be read and assigned. A container assigned to a global was freed while the global still used it.
- **A `String` of `salivo.std.strings` gives its bytes back.** Only its small header was freed. A string whose address was taken with `strtoptr` is freed too.
- **Two modules with a function, constant, struct, enum or trait of the same name:** each module uses its own. This also holds for a type of the program with the name of a std type (`struct DateTime`), and for two std modules with such a type (`time` and `datetime`). Before, private functions with the same name did not compile, and private constants with the same name gave the value of the wrong module without an error.
- **Plain types named like a built-in generic:** a program may declare `struct Vec`, `struct Map`, `struct Slice`, `enum Result { Ok, Err }` or `enum Option { ... }` without type parameters and still use `Vec<T>` or `Option<T>`. Before, the compiler stopped with "cannot resolve destructor".
- **Writing into a container inside a container:** `set<Vec<int>>(get<Vec<Vec<int>>>(vv, 0), 0, x)` changed a copy, so the new value was lost, when the program replaced elements in this way elsewhere.
- `set<Vec<T>>(v, i, push<T>(get<Vec<T>>(v, i), x))` appends in place. It copied the whole vector every time.
- **The absent side of a Result or Option:** `.error` of an `ok` and `.value` of an `err` or `none` read as an empty value of their type. With a struct payload the program crashed.
- **Order of declarations:** a struct can name a type that is declared later in the file or in a module imported later, and `impl Drop` can stand after the struct that holds the type. Before, that destructor never ran.
- `Result<Vec<int>, HashMap<string, int>>` and other nested types with commas are accepted.
- The result of a function that returns nothing is a compile error where a value is needed (SEM086). Before, the variable held a random value.
- `assertEq` on strings is a compile error that names `assertStrEq`: it compared addresses. The same goes for `assertNe`.
- **A parameter that is assigned a field** (`p2 = p1.b; p2.s = "x";`) did not compile: the compiler took it for the type of `p1`. `p2` also stays valid when `p1.b` is replaced later; before, it was freed with the old value.
- Converters work after a call and a field: `load(3).name:upper`. Before, only the field name was taken.
- `v[i]`, and calling a variable that holds a function, give an error that says what to do.
- **Kiln:** `f(a, x * 3 + c)` could pass an old value of `x`.
- **Windows:** paths of more than 260 characters and file names outside the system code page work. `removeFile` reports a failure.
- **`--deny fs`, `process`, `env` and `dynload` (Kiln)** refused every program, even one that only prints, because of the runtime's own crash handling: it reads `SALIVO_BACKTRACE`, loads `dbghelp.dll` and opens the running executable for a backtrace, and ends the process after a stack overflow. Those uses no longer count; any other use of the same calls is still refused. `--caps` lists them on a `runtime:` line.
- **A panic backtrace on Windows** loads `dbghelp.dll` from System32 only. A DLL of that name beside the program was loaded before.
- **`--deny` (Kiln)** let some calls through that belong to a category:
  - `process`: ending another process (`childKill`) and `reboot` on Linux and macOS;
  - `fs`: symbolic links, file versions, icons and font files on Windows; `statx`, `mount`, directory watches and opening a terminal on Linux;
  - `env`: `envList` on Linux;
  - `ui`: every call into `user32` and `gdi32`, also reading the windows of other programs.
- **Long texts:** `salivo.std.text`, `json`, `csv`, `toml`, `regex`, `template` and `encoding` took quadratic time on long strings, on TOML files with many keys or tables and on texts with many regex matches. The time now grows with the length.
- **TOML:** each `[[item]]` has its own sub-tables and dotted keys. Before, `[p.s]` under a second `[[p]]` was refused as a duplicate. The new `tomlFindSubTable` finds the sub-table of an item.
- **Folders without read permission:** `dirlist`, `dircount` and `walkResult` report an error; they gave an empty result.
- **Linux and macOS:** `copyFile` keeps the permission bits, and `spm build --release` writes the program. It found nothing and still reported success.
- **wasm32:** `fromStr`, and `move` and `fill` of `salivo.std.mem`, did not link. The bytes of a `String` are freed, and `isallocated` knows blocks of `alloc`.
- `sf` finds `func main` anywhere in a line and ignores a `main` in a comment. A package is rebuilt when the runtime sources changed.
- `salivofmt`, `salivolint` and `salivodoc` print the release version, and `spm test` says how many files in folders under `tests/` it left out.

### New
- `salivo.std.fs`: `dirEntries` (names as a vector, so a name with a line break stays whole), `fileKind` (what a path is, without opening it) and `pathClean` (resolves `.` and `..`).
- `salivo.std.io`: `stdoutOk` says whether the text of `out` and `outln` arrived.
- **macOS:** `salivo.std.sys` gives the process list, the program of a process, memory, CPU time, disk capacity and network bytes, and drives terminals; `shellOpen` works.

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
