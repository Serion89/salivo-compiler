# Stage 37.1 — WASM32 Backend

The self-hosted Stage 3 compiler can emit a WebAssembly module for a single Salivo source file.

```
sf build app.sal --target wasm32          # -> build/app.wasm
node scripts/wasm_host.mjs build/app.wasm # run it (stdout + exit status)
```

`-O 0|1|2|3` selects the optimization level as for native builds. Verification:
`python scripts/stage34_6_37_1.py 37.1` writes `STAGE_37_1_VERIFICATION_REPORT.json`.

## Pipeline

`sf` runs its own parser and semantic analysis, then calls the Stage 3 compiler with
`SALIVO_TARGET_TRIPLE=wasm32-unknown-unknown`. Stage 3 emits LLVM IR for that triple
(`compiler/stage3/backend.sal`, `targetIsWasm32` / `compileWasmModule`) and links it with clang
and `wasm-ld` against the freestanding wasm runtime. There is no libc and no `--allow-undefined`.

Rules that fail closed:

- `--target wasm32` needs the Stage 3 compiler. `--compiler rust` is refused, and so are packages
  (`salivo.toml`). A failed wasm build never falls back to a native build.
- Unknown targets are refused.
- A program that uses a native-only runtime API fails to link. It reports
  `app.sal uses 'fopen', a runtime API not available on wasm32`.

## Target and data layout

| Item | wasm32 |
| --- | --- |
| Triple | `wasm32-unknown-unknown` |
| Data layout | `e-m:e-p:32:32-...-i64:64-n32:64-S128` (little-endian) |
| LLVM pointer / C `void*` | 4 bytes (asserted in the runtime) |
| Salivo `int` | i64, 8 bytes, wrapping two's complement (same as native) |
| Salivo `float` | f64 |
| Stack alignment | 16 bytes |

Stage 3 represents every Salivo value as an i64 slot. A reference stored in a slot is a 32-bit
linear-memory address, zero-extended to 64 bits, and it is truncated back to a 32-bit pointer
when used. String, Vec and HashMap lengths stay `int` (i64), as the language defines them. The
`%String = { ptr, i64, i64 }` type is therefore 24 bytes: a 4-byte pointer, 4 bytes of padding,
then the length and the capacity.

## Module ABI

| Kind | Name | Signature | Meaning |
| --- | --- | --- | --- |
| import | `salivo.write` | `(fd i32, ptr i32, len i32) -> ()` | Write bytes to stdout (fd 1). |
| import | `salivo.exit` | `(code i32) -> ()` | End the program. Never returns. |
| export | `_start` | `() -> ()` | Run `main`, then call `salivo.exit(status)`. |
| export | `memory` | memory | Linear memory, growable up to 256 MiB. |

A program that uses no browser API has no other imports. `scripts/wasm_host.mjs` is the reference
host. It validates the module, instantiates it, and maps `exit` to the process exit status.
Programs that use `salivo.std.browser` (Stage 37.2) also import module `browser` and export
`salivo_br_invoke`; they run in a browser through `scripts/salivo_browser.mjs`
(docs/STAGE_37_2_BROWSER.md) and are refused by the Node host.

## Memory model and allocator

- The heap starts at `__heap_base`. Stack and data layout follow `wasm-ld` defaults.
- Allocations use power-of-two size classes from 16 bytes up to 1 GiB. Each block carries a
  16-byte header, so every block is 16-byte aligned. Each class has one free list.
- `realloc` stays in place while the block's class is big enough.
- New memory comes from `memory.grow`. If it fails, or the request is too big, the program prints
  `panic: out of memory` and exits with status 134. It never returns NULL.
- A double free or invalid free is fatal, with status 134.
- Limitation: freed blocks are not merged or split, so the heap can waste up to 2x on odd sizes.

## Runtime failures

Bounds failures, `panic` and assertion failures print the same message as native and exit with
the same status. Out-of-memory exits with status 134. A trap such as `unreachable` is reported by
the host as `wasm trap` and status 134.

## Supported runtime features

- Control flow, functions, recursion, and integer and float arithmetic.
- `global` variables, including `string` globals (fixed in 37.2: their accessors were typed `ptr`
  while every call site passes `i64`, which is a call-type mismatch on 32-bit pointers).
- `salivo.std.mem` `allocate` / `alloczero` / `deallocate` / `reallocate` with `readi64` /
  `writei64` (blocks are 16-byte aligned; a larger alignment is fatal).
- Strings: concatenation, `len`, `slice`, interpolation, `:int` and `:float`, and the prelude's text functions except `upper` and
  `lower`.
- `Vec` and `HashMap` (the map index comes from `runtime_shims.c`, compiled for wasm32).
- Structs, and `Drop` at scope exit.
- `outln` and `out`, `assert*`, and `panic`.

## Unsupported on wasm32

Anything implemented by the native C runtime or by OS services fails to link:

- File system: `readStr`, `writeStr`, `open`, `pathExists`, and the rest.
- Environment variables and `system`/processes.
- Sockets, HTTP, `salivo.std.web`, and SQLite.
- Threads, the async runtime, and channels.
- Clocks, sleep, and random numbers.
- The crypto intrinsics.
- `:upper` / `:lower`, whose UTF-8 implementation lives in the native runtime.
- Native FFI.

Debug information is not emitted for wasm32.

The runtime's `strtod` accumulates in double precision. It can round differently from a correctly
rounded libc for inputs with more than 17 significant digits. `%f` formatting matches libc for
magnitudes below 2^63.

## Release integration

A wasm module is signed as an attestation with `target = "wasm32"` and
`artifact_kind = "wasm-module"` (Stage 34.6, `docs/STAGE_34_6_SUPPLY_CHAIN.md`). The test
`crates/salivo_cli/tests/stage_37_1_wasm_release.rs` builds a module and signs it. It publishes
the module to a directory registry, retrieves it, verifies it and runs it. It checks that each of
these is rejected: a tampered module, a tampered target field, a native executable substituted
under the same identity, and a validly signed native attestation.

## Tests

The programs are in `tests/stage37_1/`. `features`, `ints`, `memory` and `text` must produce the same
output and exit status as the native Stage 3 build at wasm `-O0`, `-O1` and `-O2`. `panic` must
fail at the same point as native. `oom` must exit with status 134. `unsupported` must be rejected
at link time. Two builds of the same module must be byte-identical.
