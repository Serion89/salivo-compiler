# Kiln: design notes

Kiln is the native backend of the Salivo compiler. It turns Stage 3's LLVM IR text into x86-64 and AArch64 machine code, writes COFF and ELF objects, and links them with its own PE and ELF linkers. No LLVM code generator and no external linker runs. It is selected with `sf build --backend kiln` (or `SALIVO_BACKEND=kiln`); the LLVM backend stays available and serves as the reference for every check below.

This page summarizes the design decisions and what was measured. The code is in `compiler/stage3/native/`; the test tools are in `compiler/custom_backend_test/tools/`. Measurements come from the maintainer's machine at the time of the change and are given to show the effect of each decision, not as a benchmark result. Current benchmark results are published with each release (see `benchmarks/README.md`).

## 1. Why a second backend

- **Trust.** `--deny` and `--certify` (section 7) make claims about the machine code of a program. A checker that reads only the finished object file is credible when the whole path from IR to executable is small and open.
- **Speed of the toolchain.** A Kiln build needs no external code generator or linker, and Stage 3 compiles itself faster with Kiln than with a cold LLVM cache (section 8).
- **Control.** Language-specific facts (bounds checks, ownership calls, overflow checks) can be removed by proof in the backend instead of surviving as opaque calls.

## 2. Pipeline

```
Stage 3 front end -> LLVM IR text (.ll)
   ll_lift     .ll -> LIR
   lir_verify  type and dominance checks
   lir_opt     inlining, mem2reg, CSE, range-based check removal, loop passes
   lir_ra      linear-scan register allocation
   isel_x64 / isel_a64    instruction selection and encoding (enc_x64 / enc_a64)
   coff_writer / elf_writer   object files
   link_pe / link_elf         executables
   kiln_check, ledger         machine-code checker, resource certificate
```

**The input is LLVM IR text, not Stage 3's SSA.** Stage 3 already writes a `.ll` file. Lowering that text keeps everything Stage 3 does before it (ownership and drop planning, string coercions, the hand-written runtime IR for the allocator, strings, `Vec` and `HashMap`) unchanged and already tested. It also makes the LLVM path an exact oracle: the same `.ll`, built directly or round-tripped through LIR, must behave identically. Measured over 77 test programs, Stage 3 emits a small, regular subset of LLVM: calls, branches, integer and float arithmetic and compares, loads and stores (including monotonic atomics), `getelementptr`, `phi`, `select`, the integer and float conversions, `alloca`, and the intrinsics `memcpy`, `memmove`, `memset`, `sqrt`, `ctlz` and thread-local addresses. It has no `switch` and no aggregates. The cost is a text round trip: about 0.2 s for a 4,500-line `.ll` when this was decided.

When Kiln is selected, Stage 3 skips its own SSA optimizer: `lir_opt` does that work, and a compiler built without the SSA optimizer ran equally fast.

## 3. LIR

LIR is typed, block-structured, with virtual registers and explicit memory. The main decisions:

- **Storage is raw memory, not language containers.** Every table is a growable integer array (`rawvec.sal`), and a function or module is an integer handle to a table of columns. The backend is compiled by the bootstrap's first generation, whose ownership analysis mishandled nested containers and struct field assignment; using neither keeps the backend safe to bootstrap, and it is also compact and fast.
- **Constants are instructions; every operand is a vreg.** `iconst` and `fconst` define vregs, so an instruction's operands are a plain slice of a shared pool. One operand representation serves isel, register allocation and the interpreter.
- **Block parameters instead of phi nodes.** Branches pass arguments. SSA construction and the out-of-SSA parallel copies become simple, and no phi operand has to track predecessor order. The entry block's parameters are the function's parameters.
- **Overflow checks are a separate `chk` op** returning an overflow flag, while the arithmetic itself wraps. Range analysis deletes a `chk` when overflow is impossible, and isel fuses `add`, `chk` and the branch into `add` + `jo` (x64) or `adds` + `b.vs` (AArch64).
- **Integer semantics.** Arithmetic wraps. Shift counts are taken modulo the bit width, as the hardware does. Division by zero and signed `MIN / -1` are undefined in LIR; the interpreter traps. Values are canonical: sign-extended to 64 bits, `i1` as 0 or 1.
- **Floats are IEEE bit patterns**, printed as hex in the text format so a round trip is exact.
- **The text format is canonical:** printing a parsed program gives the identical text, which the tests check.
- **A verifier and an interpreter** come with the IR. The verifier has its own dominator computation; the interpreter runs LIR directly (a 16 MiB flat memory, 50 million step limit) and is the reference for the LIR tests.
- **Call sites whose type differs from the declaration become indirect calls.** Stage 3's IR sometimes calls a function with a different signature than its `declare`; LLVM accepts that because pointers are opaque. `ll_lift` lowers such a call through the function's address.

## 4. Code generation

- **First version: every vreg in a canonical 8-byte stack slot.** Each operation loads its operands into scratch registers, computes in 64 bits and re-canonicalizes narrow results. It was simple enough to gate against LLVM before any optimization existed (all test programs matched; a Stage 3 built entirely by Kiln rebuilt itself byte for byte).
- **ABI lives in isel.** Win64 (shadow space, XMM and GPR duplicate for variadic float arguments), System V and AAPCS64 are small enough that only isel needs them.
- **Linear-scan register allocation** (Poletto and Sarkar), x86-64 and AArch64. One interval per vreg without holes; spill weight is definitions plus uses, each counted 8^loop depth; a branch argument and its parameter prefer each other's register, which removes loop-carried copies. Constants get neither a register nor a slot: isel rematerializes them. Caller-saved registers are used only by intervals that cross no clobber. A splitting allocator was left out until the gates showed it would pay for its code.
- **Encoders pick the same form an assembler picks.** Each encoding is checked against the bytes clang's assembler produces (`golden.py`), for every instruction form Kiln emits.
- **Debug information.** `sf build -g` writes CodeView and Kiln's own PDB (`pdb.sal`) on Windows, and DWARF 4 with `.eh_frame` on Linux. A panic can print its call stack (`SALIVO_BACKTRACE=1`), and `--strip` drops symbols. Unwind data (`.pdata`/`.xdata` on Windows, CFI on Linux) is always emitted, and a dbghelp-based gate walks real stacks.

## 5. The optimizer (`lir_opt.sal`)

It runs between the verifier and isel, is on by default (`SALIVO_KILN_OPT=0` turns it off), and the verifier checks its output again.

1. **Inliner** for callees of at most 40 instructions (not self-recursive, a bounded total per caller). The caller block is split at the call and the continuation takes the call's result as a block parameter, so no phi repair is needed.
2. **mem2reg.** Slots that are only loaded and stored whole become values; iterated dominance frontiers place block parameters.
3. **One dominator-tree walk** doing constant folding, identities, scoped CSE, range folding and constant branches. Loads match only within the same memory generation (a store, call or memory op ends it). A block entered from one `cbr` edge knows that edge's condition. Lower bounds come from constants, `zext`, masks and `nsw` induction variables, so `icmp` folds by implication: with `0 <= i` and `i < len`, `i <u len` is true.
4. **Cleanup:** unreachable blocks, branch chains, DCE, dense renumbering.

**Proof-based check removal.** The runtime was shaped so that bounds checks are provable: `veclen` is branchless (a null vector reads its length from a constant zero), and `get` and `set` compare `idx u>= len` once. After inlining, the length loads are shared with the loop condition and the check folds away. `for (i = 0; i < veclen(v); i = i + 1) get(v, i)` has no bounds check left.

**Loop work** (each pass has an environment toggle for bisecting a miscompile):

- loop versioning that hoists the remaining bounds check, with the panic still at the right iteration;
- closed forms for counting loops: polynomial sums, `floor(i / d)`, and, for coupled linear recurrences, a matrix power that computes the loop's final state in at most 64 squarings. The checks include the edge values of `i64`. Example from the tests: `x = 3x + y; y = y + i^2; s = s + x - i` with one billion iterations took about 407 ms through LLVM and under a microsecond through Kiln, with equal checksums (`tests/test_kiln_algebra.sal`);
- a loop vectorizer: SSE2 first, then AVX2 and AVX-512 lanes, row bases and one check per row; portable binaries select the vector width at run time;
- a multi-block unroller;
- read-modify-write folding, VEX three-operand scalar floating point, BMI2 `mulx` for unsigned magic division, and `--optimize=cost`, which trades speed for code size.

Measured effects at the time of each change (nine or more interleaved runs, pinned): a CRC-32 loop that is a GF(2)-affine chain became a table lookup, 2.04x slower than LLVM to 0.47x; a Huffman frequency loop went from 1.12x to 0.89x by folding the read-modify-write. Optimizations that were surveyed and *not* built because the measurement did not justify them (concat-chain fusion, escape analysis, reference-count elision) were left out: the rule is to build a pass only when a profile shows the cost.

## 6. Linkers

**PE (`link_pe.sal`).** Reads only the short import members of `.lib` files (symbol to DLL and name) and never links static library members. The reason: lld pulls about 35 startup objects of the MSVC runtime (guard CF, load config, GS cookie, `mainCRTStartup`), while Salivo's runtime needs five non-import symbols. Kiln synthesizes them: an entry stub over the UCRT, `__chkstk`, the TLS index and directory, `_fltused`, and `atexit`. COMDATs are resolved as "any", `.drectve` is read for default libraries, and weak externals use their tag symbol. Section garbage collection follows `/OPT:REF`: non-COMDAT sections are roots, COMDATs survive only if a relocation reaches them, which keeps executables small and leaves unreferenced runtime code (and its imports) out. `.pdata` is merged and sorted; the image has a `.reloc` section (ASLR), the conventional DOS stub, a content-hash timestamp and a valid checksum, so the same input gives the same bytes.

**ELF (`link_elf.sal`).** Writes static executables against musl on any host, one R+X load segment with 64 KiB alignment, and keeps `.eh_frame` and DWARF.

**Codegen for AArch64** uses the same value model and the same LIR. Its ELF objects were checked against clang's `-O0` output for the same programs under QEMU user mode (`scripts/native_run.py`), and a Stage 3 built by Kiln for `aarch64-unknown-linux-musl` rebuilt itself twice with identical output under QEMU.

## 7. What Kiln can prove about a program

These features exist because Kiln's linker and code generator are small enough to reason about.

**Capability-enforcing link (`--deny`, `--caps`).** After section garbage collection the PE linker knows exactly which imports live code can reach, and classifies each into a capability category: `net`, `process`, `thread`, `fs`, `env`, `registry`, `service`, `dynload`, `gpu`, `ui`, `time` (everything else is `core` and never denied). `sf build --deny net,process app.sal` fails if reachable code, including the runtime and dependencies, can call a denied capability, and the error names the call chain, for example:

```
denied capability 'net': inet_pton (WS2_32.dll), reached via main -> tcpRoot -> tcpListen -> ... -> inet_pton
```

`--caps FILE` writes the capability set with the imports that grant each one. The aim is to catch a dependency update that starts opening sockets or spawning processes at build time. Every function is written in its own COMDAT section (like `-ffunction-sections`) so that the reachability is precise. Limits: categories come from import names, so a raw `syscall` or a hand-built function pointer bypasses them (Kiln never emits one, and `dynload` is its own category because it reaches anything); the report shows one call chain, not all; the PE linker enforces this, the ELF linker does not yet.

**Machine-code checker (`kiln_check.sal`).** An independent validator that reads only the object file, never the compiler's data, and decodes every instruction of every function. It accepts only the forms `enc_x64` emits (anything else, including `syscall`, is rejected) and proves: the prologue and epilogue shapes, so the stack is balanced at every return; every rbp- or rsp-relative access lies inside the frame or the incoming argument area; absolute operands are only the thread pointer; every jump lands on an instruction boundary inside its function; every direct call and rip-relative operand carries a relocation. It recomputes the worst-case stack from the call graph. On Stage 3's own object it checks 1,743 functions and 993,311 stack accesses. Tampered objects (a frame store moved out of the frame, a `syscall` planted in padding, a jump into the middle of an instruction, a write to `rsp`) are rejected with the reason. Trusted and stated in the certificate: accesses through other pointers rely on Salivo's bounds checks and ownership; C code is not checked. AArch64 is not covered yet.

**Ledger (`ledger.sal`, `--budget`, `--certify`).** Embeds a JSON certificate in the binary (a `.ledger` PE section or an ELF note): the worst-case stack (Kiln frame sizes plus the deepest callee over the LIR call graph, for `main` and for every address-taken function; calls into C cost a stated allowance) and the total heap bytes `main` allocates when that is constant. The answer is "unknown, with the reason" for recursion, allocation in a loop, non-constant sizes or indirect calls. The checker recomputes the stack bound from machine code and the driver requires the two to agree.

**Certified instruction bounds (`--sla N`).** From the object's machine code alone the checker derives an upper bound on the instructions a call of `main` runs, and on the number of calls into C. It handles loops by proving trip counts from the exit test, the induction update and the start value; a loop it cannot prove makes the function unbounded and says why. Gates: on 61 bounded test programs and 33 bounded fuzz programs, single-stepping the real process gave counts at or below the bound every time; seven tampered objects changed the bound exactly as expected. Not covered: C instructions, input-dependent bounds, time (cache misses make time unprovable).

## 8. Runtime and compile-time decisions that matter

- **The allocator takes pages from the OS** (`VirtualAlloc` and `mmap`), not from the C runtime's `malloc`. It is Salivo's own IR (size classes up to 64 KB, page regions above, a per-thread cache). Breaking the call cycle between `salivo_alloc` and `salivo_str_alloc` was needed so the Ledger's stack bound is not unknown for every program.
- **Salivo symbols must not capture the C runtime's libc calls.** A Salivo function named like a libc function would silently replace it when objects are linked together; runtime-module names are prefixed.
- **Private names are not module-scoped.** In a directory build, two modules each declaring a private `const` of the same name silently replaced one another. Private helpers carry a module prefix.
- **Borrowed gets.** `let x = get<T>(v, i)` does not copy the element when `x` is only read, `v` is a read-only parameter, and nothing in the function can remove or replace elements. A whole-program fixpoint finds the read-only parameters. A differential run of every test, example and benchmark program (373 programs) matched the old compiler on both backends.
- **Compile speed.** Stage 3 compiling itself, measured in one session on the maintainer's machine: Kiln 6.03 s, LLVM with a cold ThinLTO cache 30.8 s, LLVM with a warm cache 8.6 s; peak memory 2.41 GB for Kiln and 2.78 GB for LLVM. The margin over a cold cache is large, over a warm cache it is thin, and machine state moves both. The first cut of this work took 16 s: the time was in the front end (a file reopened for every 4 KB chunk, a scan of the whole function for each binary operation's operands, per-block predecessor lists rebuilt on every iteration), not in Kiln.
- **Bootstrap.** The compiler is built in three generations; C2 and C3 must be bit-identical (`sf bootstrap --clean --freeze`). With Kiln, C1 can be built by the installed Stage 3 compiler (`--seed PATH`) or by the Rust pipeline (`--seed rust`).

## 9. How Kiln is tested

Every decision above was gated by differential testing against the LLVM path, because the same Stage 3 `.ll` feeds both.

| Gate | What it compares |
| :--- | :--- |
| `ll_diff.py` | Each test program built from its `.ll` directly, round-tripped through LIR, compiled by Kiln and linked by Kiln's linker (`--native`, `--link=kiln`), or built by Stage 3 itself with `SALIVO_BACKEND=kiln` (`--driver`). Stdout and exit code must match; programs whose reference output changes between two runs are reported as nondeterministic and not compared. |
| `ll_selfhost.py` | A Stage 3 round-tripped or compiled by Kiln builds itself and test programs byte for byte. |
| `lir_tests.py` | Valid LIR programs parse, print back identically, verify and run in the interpreter with the expected output; malformed ones are rejected with the expected error code. |
| `golden.py` | Every instruction encoding against clang's assembler. |
| `fuzz_sal.py` | Random typed programs (integer and float arithmetic, calls, strings, `Vec`, counting loops with polynomial and recurrence bodies) built through both backends, with and without Kiln's optimizer; output and exit code must match. |
| `writes_gate.py`, `insn_gate.py`, `insn_tamper.py` | The checker's register-write decoder against the goldens, the instruction bound against a single-stepped run, and the checker against patched objects. |
| `bench_gate.py`, `benchmarks/run.py` | Speed against LLVM, with output equality required. |

The rule that came out of this: a new optimization lands only with its own environment toggle, a test program whose output equals LLVM's, a fuzzer shape that exercises it, and a rerun of the gates above.

## 10. Known limits

- Kiln targets Windows x64, Linux x64 and Linux arm64. macOS and wasm32 still go through LLVM.
- The machine-code checker and the instruction bound cover x86-64 only.
- `--deny` is enforced by the PE linker only.
- The `.ll` text round trip is a cost a direct SSA-to-LIR path could remove; profiling has not yet shown it to matter more than the work after it.
- Some pure-integer counted loops that LLVM vectorizes with AVX-512 (multiplies, shifts and compare-and-blend lanes) still run scalar in Kiln.
