<p align="center">
  <img src="salivo_logo.png" alt="Salivo" width="160">
</p>

<h1 align="center">Salivo</h1>

<p align="center">Write safe native code without the ceremony.</p>

---

```salivo
module main;
><salivo.std.core::{Result, ok, err, outln};

pub struct Guard { id: int }
impl Drop for Guard { func drop(self) { outln($"release {self.id}"); } }

func port(text: string) -> Result<int, string> {
    if (len(text) == 0) { return err<int, string>("empty port"); }
    return ok<int, string>(text:int);
}

func start(text: string, name: string) -> Result<int, string> {
    let guard = Guard { id: 1 };
    let p = port(text)?;                       // on Err: return early, the guard is still released
    outln($"{name:trim:upper} listens on {p:str}");
    return ok<int, string>(p);
}
```

`start("8080", " salivo ")` prints `SALIVO listens on 8080` and then `release 1`. `start("", "x")` returns `Err("empty port")` and also prints `release 1`: values are freed and `Drop` runs when their scope ends, on every path, without a garbage collector.

## What is in this repository

This is the Salivo compiler, version 1.1.29, the first release of the 1.1 line. Kiln ships in every 1.1.29 installer: Windows x64, Linux x86-64 and arm64, and macOS Apple Silicon. The installers are in the [SDK repository](https://github.com/Serion89/Salivo).

 The production compiler (Stage 3) is written in Salivo and compiles itself; every change is checked by a bootstrap that must rebuild the compiler bit for bit. It has two backends: **LLVM**, and **Kiln**, our own code generator with our own PE, ELF and Mach-O linkers, which needs no LLVM at all. The repository also holds the Rust command-line tools (`sf`, `spm`, `salivofmt`, `salivolint`, `salivo-lsp`, `salivodoc`), a Rust compiler used to build the first bootstrap generation, the standard library (web, database, UI, desktop and game modules among them), the tests, the benchmarks and the VS Code extension.

## Architecture

```
  source (.sal)
      |
      v
  lexer, parser ............ compiler/stage3/lexer.sal, tokens.sal, parser.sal, ast.sal
      |
      v
  semantic analysis ........ compiler/stage3/semantic.sal   types, scopes, generics, ownership and drop plans
      |
      v
  HIR ...................... compiler/stage3/hir.sal        desugared program, one entry per declaration
      |
      v
  MIR, SSA, optimizer ...... compiler/stage3/mir.sal, ssa.sal, optimizer/   control-flow graph, SSA, SCCP, GVN, LICM, DCE
      |
      v
  LLVM IR text (.ll) ....... compiler/stage3/backend.sal
      |
      +--------------------------------------+
      |                                      |
      v                                      v
  LLVM backend                         Kiln (SALIVO_BACKEND=kiln)
  clang compiles and links             compiler/stage3/native/
  the .ll                                ll_lift      .ll -> LIR (typed, block parameters instead of phis)
                                         lir_opt, lir_ra   optimizer and register allocation
                                         isel_x64 / isel_a64, enc_x64 / enc_a64   instruction selection, encoders
                                         coff_writer / elf_writer   object files (PE, ELF)
                                         link_pe / link_elf         own linkers, no external linker (the macOS arm64 Mach-O output is
                                                      written by Kiln too)
      |                                      |
      +------------------+-------------------+
                         v
                  executable (PE, ELF or Mach-O)
```

Kiln checks its own output (`kiln_check.sal`, `lir_verify.sal`) and can write a capability manifest and an instruction-bound certificate for a program (`sf build --help`: `--deny`, `--certify`).

## Targets

| Target | LLVM backend | Kiln |
| :--- | :--- | :--- |
| Windows x64 | yes | yes |
| Linux x64 | yes | yes (links statically against musl) |
| Linux arm64 | not verified | yes (run under QEMU by `scripts/native_run.py`) |
| macOS arm64 | yes | yes (Mach-O, ad-hoc signed) |
| macOS x86-64 (Intel) | yes | no |
| wasm32 (`--target wasm32`) | yes (needs clang and `wasm-ld`) | no, planned |

## What is new in 1.1.29

- Kiln builds Windows x64 (PE), Linux x86-64 and arm64 (ELF, static musl) and macOS arm64 (Mach-O, ad-hoc signed) executables without LLVM. Select it with `SALIVO_BACKEND=kiln` or `--backend kiln`; LLVM stays the default.
- Capability policies (`SALIVO_DENY`, `SALIVO_CAP_MANIFEST`), the resource Ledger and the machine-code certificate (`SALIVO_BUDGET`, `SALIVO_CERTIFY`) work on every Kiln target.
- Breaking changes: a plain `let` is immutable (reassigning it, or writing a field through it, needs `let mut`); a struct literal must set every field; an enum may not declare a variant twice; shift amounts are masked by 63; every NaN prints `nan`; a stack overflow exits with code 134 and a message.
- Details of the optimizer work and the fixes: [CHANGELOG.md](CHANGELOG.md).

## Building from source

Prerequisites: Rust (stable) with `cargo`, the LLVM 16 libraries, Clang 14 or newer, Python 3.10 or newer, and several GB of free RAM for the bootstrap.

```bash
git clone https://github.com/Serion89/salivo-compiler.git
cd salivo-compiler

cargo build --release                                  # sf, spm, salivofmt, salivolint, salivo-lsp, salivodoc
./target/release/sf bootstrap --clean --freeze --seed rust
```

`sf bootstrap` builds the Stage 3 compiler in three generations (C1, C2, C3) and checks that C2 and C3 are identical. `--seed rust` builds C1 with the Rust compiler, which is what a machine with no Salivo installed needs; with an installed Stage 3 compiler, leave `--seed` out (or pass `--seed PATH`). The result is in `target/bootstrap/`. `python scripts/build_sdk.py --verify` packages everything into an installable SDK under `dist/`.

Try it:

```bash
./target/release/sf run hello.sal
./target/release/sf build --backend kiln hello.sal
```

## Testing

| Gate | What it checks | Command |
| :--- | :--- | :--- |
| Rust tests | The CLI, the bootstrap logic and the language suites | `cargo test --workspace` (or `cargo test -p salivo_cli`) |
| Fixpoint | The compiler rebuilt by itself is bit-identical (C2 equals C3) | `sf bootstrap --clean --freeze` |
| Differential fuzz | Random typed programs give the same output through LLVM and through Kiln | `python scripts/fuzz_sal.py --count 200 --jobs 4` |
| `ll_diff` | The `.ll` of every test program survives LIR and a round trip, and Kiln-built programs match the LLVM-built ones | `python compiler/custom_backend_test/tools/ll_diff.py --native` |
| Golden encodings | Each x64 or arm64 instruction encoding matches the bytes clang assembles | `python compiler/custom_backend_test/tools/golden.py check x64` |
| LIR tests | The LIR text format, verifier and interpreter | `python compiler/custom_backend_test/tools/lir_tests.py` |
| Programs | Each file in `tests/` is a runnable program | `sf run tests/test_vec.sal` |

The Kiln tools use the Stage 3 compiler in `~/.salivo/bin` unless `KILN_SALIVOC` names another one.

## Benchmarks

`benchmarks/` holds the programs and one runner, `benchmarks/run.py`, which compares Kiln with LLVM (and with C where a reference exists) on the 50-program and 100-program suites, the gate programs and the runtime speed suites:

```bash
python benchmarks/run.py --suite bench50
```

The runner pins one core, runs at high priority, interleaves the binaries and reports the minimum of 11 runs. [benchmarks/README.md](benchmarks/README.md) explains the method and how to reproduce each suite. Results are published at each release.

## Repository layout

```
compiler/stage3/             the self-hosted compiler; native/ is Kiln
compiler/custom_backend_test/  Kiln test programs and tools
compiler/stage1/, compiler/backend/, bootstrap/   further compiler stage sources written in Salivo
crates/                      Rust compiler, runtime C sources, the sf and spm tools
std/                         standard library; std/runtime/ is compiled into programs
lsp/, tooling/, package/     language server, formatter and linter, package manager sources
packages/, examples/, demos/ official packages and sample programs
tests/                       language, standard library and runtime tests
benchmarks/                  benchmark programs and run.py
scripts/                     bootstrap helpers, fuzzer, SDK build, stage verifiers
editors/vscode/              VS Code extension
docs/                        design notes and stage specifications
```

## Documentation

- [docs/DESIGN.md](docs/DESIGN.md): how Kiln works and why, with measurements.
- [docs/PROJECT_LAYOUT.md](docs/PROJECT_LAYOUT.md): where each file of a Salivo project goes (`spm new`).
- [docs/SYNTAX_AND_CLEAN_DESIGN_SPEC.md](docs/SYNTAX_AND_CLEAN_DESIGN_SPEC.md): the language rules.
- Standard library specifications: [runtime](docs/STAGE_36_1_RUNTIME.md), [HTTP](docs/STAGE_36_2_HTTP.md), [web](docs/STAGE_36_3_WEB.md), [databases](docs/STAGE_36_4_DB.md), [wasm32](docs/STAGE_37_1_WASM.md), [browser](docs/STAGE_37_2_BROWSER.md), [UI](docs/STAGE_37_3_UI.md), [desktop](docs/STAGE_38_1_DESKTOP.md), [game](docs/STAGE_38_2_GAME.md), [engine](docs/STAGE_38_3_ENGINE.md).
- The language manual ships with the SDK (`docs/SALIVO_BOOK.html` in the install).

## Maintainers

- [Sahil Bhatt (@Serion89)](https://github.com/Serion89): creator and lead maintainer.
- [@Ciel-441](https://github.com/Ciel-441): core maintainer of Salivo and Kiln (edge cases, bug finding and triage).

See [MAINTAINERS.md](MAINTAINERS.md).

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md). Contributions need a signed Contributor License Agreement (a bot asks on your first pull request), so that the project can keep offering a commercial license next to the public one.

## Security

Report vulnerabilities privately, as described in [SECURITY.md](SECURITY.md).

## Source and license

The compiler and Kiln source is coming soon to this repository, with no date set yet. It will be source available under the Functional Source License, and each release becomes open source (Apache-2.0) after two years. The FSL is not an OSI open-source license.

- The compiler, Kiln, the tools and the scripts are under the **Functional Source License 1.1 with an Apache 2.0 future license (FSL-1.1-ALv2)** ([LICENSE](LICENSE)). In plain words: you may read, build, modify and use the code for any purpose, including commercial use, except offering a competing product or a hosted service made from it. Two years after a release is published, that release becomes Apache-2.0.
- The standard library in `std/`, including `std/runtime/`, is under **Apache-2.0** ([std/LICENSE](std/LICENSE)). It is compiled into your programs.
- **Programs you write and compile with Salivo carry no Salivo license terms.** You can license them as you like.
- The installers in the [SDK repository](https://github.com/Serion89/Salivo) use the same FSL-1.1-ALv2 from version 1.1.29. Versions up to 1.0.29 were released under the Business Source License 1.1 and keep those terms.
- Third-party code keeps its own license: [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt).
- A **commercial license** is available for what the FSL does not allow (a competing compiler, toolchain or hosted service built on this code) and for companies that want a warranty, support or indemnity. Open an issue titled "Commercial license" or write through the profile at [github.com/Serion89](https://github.com/Serion89).

## Trademark

"Salivo" and the Salivo logo are trademarks of Serion89. See [TRADEMARK.md](TRADEMARK.md) for what you may do with the name.
