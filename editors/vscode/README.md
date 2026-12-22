# Salivo Programming Language for Visual Studio Code

Salivo is a compiled, general-purpose programming language for native programs. The current version is 1.2.31. Salivo runs on Windows x64, Linux x64, Linux arm64 and macOS arm64 (Apple Silicon). Intel Macs are not supported. The compiler is self-hosted: it is written in Salivo and compiles itself, and so are the command-line tools. Salivo has its own native backend, Kiln, which builds executables without LLVM. Kiln is opt-in; LLVM is the default backend. Salivo is released under the Functional Source License (FSL-1.1-ALv2). Install it from [salivo.pages.dev](https://salivo.pages.dev).

This extension adds editor support for Salivo `.sal` files: language server diagnostics, one-key run, build, check, format, lint and test, syntax highlighting and snippets.

```salivo
pub func main() -> int {
    outln("Hello, Salivo!");
    return 0;
}
```

---

## What is Salivo?

Salivo is a programming language that compiles to native executables. Values free what they own when they leave scope, so Salivo has no garbage collector and no manual `free`. Errors are values: `Result` and `Option` carry them, and the postfix `?` operator returns an error early. A type that implements `Drop` releases its resource (a file, a socket, a lock) at a known point.

The standard library covers web servers (HTTP/1.1 and HTTP/2), PostgreSQL, MySQL and SQLite clients, a WebAssembly UI framework, JSON, regex, cryptography, async tasks and a desktop game library. Salivo was created by Sahil Bhatt ([@Serion89](https://github.com/Serion89)).

---

## How do I install Salivo?

Download the installer from [salivo.pages.dev](https://salivo.pages.dev). The Windows installer also installs this extension.

The extension needs the Salivo toolchain (`sf`, `spm`, `salivofmt`, `salivolint`, `salivo-lsp`). The command **Salivo: Install SDK / Toolchain** in the Command Palette starts the installation. You can also install it yourself.

Windows (PowerShell):
```
irm https://raw.githubusercontent.com/Serion89/Salivo/main/get.ps1 | iex
```
Linux (x86-64 and arm64) and macOS (Apple Silicon):
```
curl -fsSL https://raw.githubusercontent.com/Serion89/Salivo/main/get.sh | sh
```
Or download an installer from the [Salivo website](https://salivo.pages.dev) or the [latest release](https://github.com/Serion89/Salivo/releases/latest): the Windows setup, a Linux `.deb`, `.rpm` or `.tar.gz`, or the macOS tarball (extract it and run `sh install.sh`).

Both one-line installers check the SHA-256 of the download before installing. After installing, open a `.sal` file and press `Ctrl+F5`.

To start a project, use the scaffolder: `spm new app`, or `spm new api --template web`, `spm new site --template fullstack`, `spm new game --template game`.

---

## Features

### Language and compiler

- **Native backend without LLVM.** Kiln, Salivo's own code generator and linker, builds Windows PE, Linux ELF and macOS Mach-O executables without LLVM. Select it with `--backend kiln`. See [Kiln](#kiln-the-backend-without-llvm).
- **Capability-enforcing link.** `sf build app.sal --deny net` fails the build if any reachable code can open a network connection, and names the call chain. `--deny thread` does the same for starting threads.
- **Certified memory and instruction budgets.** `--budget FILE` writes a certificate of proven stack and heap budgets and embeds it in the executable. `--sla N` fails the build unless the compiler proves `main` runs at most N instructions.
- **Web, databases, UI and games in one standard library.** No packages to download for a web server, a SQL database, a browser UI or a desktop game.
- **Functions that cannot panic.** Mark a function `total` and the compiler rejects every path in it that can panic. See [the example](#functions-that-cannot-panic).
- **Self-hosted.** The compiler, `sf`, `spm`, the formatter, the linter, the documentation tool and the language server are written in Salivo.

```
$ sf build worker.sal --deny net,thread
denied capability 'thread': CreateThread (KERNEL32.dll), reached via main -> CreateThread

$ sf build hello.sal --sla 1
instruction bound (--sla 1): main runs up to 105 instructions
```

### Editor

- **Language server.** Live diagnostics, hover and go to definition from `salivo-lsp`. It starts automatically and can be turned off with `salivo.lsp.enabled`.
- **Run in one key.** `Ctrl+F5` saves and runs the active file. Compiled binaries are cached by hash, so an unchanged program starts again without recompiling (`salivo.enableExecCache`).
- **Build.** `Ctrl+Shift+B` compiles the active file to a standalone native executable (`sf build`).
- **Check.** `Ctrl+Shift+K` runs full type checking and syntax validation without generating code (`sf check`).
- **Format.** `Shift+Alt+F` formats the document with `salivofmt`.
- **Lint.** `Ctrl+Shift+L` runs `salivolint`.
- **Tests.** **Salivo: Run Tests** runs `spm test` for the package.
- **Syntax highlighting** for the whole language, including stream imports (`><`), string interpolation (`$"..."`), `total func`, postfix modifiers such as `{name:trim:upper}`, `Drop`, and the standard library names.
- **Snippets** for `main`, functions, structs, enums, traits, `impl`, `drop`, 3-clause `for` loops, `while`, error propagation with `?`, `match`, imports, `Vec` and `HashMap`, `String`, SQLite and web routes.

### Commands and shortcuts

Shortcuts apply when a `.sal` file is active.

| Command | Shortcut |
| :--- | :---: |
| Salivo: Run File | `Ctrl + F5` |
| Salivo: Build Executable | `Ctrl + Shift + B` |
| Salivo: Check Syntax & Types | `Ctrl + Shift + K` |
| Salivo: Format Source Code | `Shift + Alt + F` |
| Salivo: Lint File | `Ctrl + Shift + L` |
| Salivo: Run Tests | none (Command Palette or editor menu) |
| Salivo: Install SDK / Toolchain | none (Command Palette) |

### Settings

| Setting | Default | Description |
| :--- | :--- | :--- |
| `salivo.lsp.enabled` | `true` | Start the language server for live diagnostics, hover and go to definition. |
| `salivo.lspPath` | *(from `~/.salivo/bin`)* | Custom path to `salivo-lsp`. |
| `salivo.executablePath` | *(from `~/.salivo/bin`)* | Custom path to `sf`. |
| `salivo.formatterPath` | *(from `~/.salivo/bin`)* | Custom path to `salivofmt`. |
| `salivo.linterPath` | *(from `~/.salivo/bin`)* | Custom path to `salivolint`. |
| `salivo.packageManagerPath` | *(from `~/.salivo/bin`)* | Custom path to `spm`. |
| `salivo.enableExecCache` | `true` | Reuse compiled binaries so unchanged programs start quickly. |

---

## Platforms

| Platform | Default backend (LLVM) | Kiln backend |
| :--- | :---: | :---: |
| Windows 10/11 x64 | yes | yes (PE) |
| Linux x64 | yes | yes (ELF, static musl) |
| Linux arm64 | yes | yes (ELF, static musl) |
| macOS arm64 (Apple Silicon) | yes | yes (Mach-O, ad-hoc signed) |
| macOS x64 (Intel) | no | no |

The default backend links programs with clang. The Windows installer offers to install LLVM (clang) and the Visual Studio C++ build tools. The Linux packages depend on clang. macOS needs the Xcode command line tools. The desktop and game libraries (`salivo.std.desktop`, `salivo.std.game`) run on Windows only.

---

## How is Salivo different from Rust, Go and Zig?

- **Rust** checks ownership with a borrow checker and lifetime annotations. Salivo has neither: a value is freed when the scope, struct or collection that owns it ends.
- **Go** frees memory with a garbage collector. Salivo has no garbage collector.
- **Zig** leaves freeing memory to the programmer, through allocators and `defer`. Salivo frees owned values automatically and runs `Drop` at scope exit.
- **All three** need third-party packages for PostgreSQL or MySQL clients, a browser UI framework or a game library. Salivo ships these in its standard library. Salivo can also fail a build that reaches a denied capability (`--deny net`) and prove instruction budgets (`--sla`).

```salivo
pub struct Conn { id: int }

impl Drop for Conn {
    func drop(self) {
        outln($"closing connection {self.id}");
    }
}

pub func main() -> int {
    let c = Conn { id: 1 };
    outln($"using connection {c.id}");
    return 0;
}
```

This prints `using connection 1`, then `closing connection 1` when `c` leaves scope.

---

## What the language looks like

```salivo
module main;

><salivo.std.core::{Result, ok, err};
><salivo.std.collections::{Vec, vecNew, push, veclen, get};

pub struct Item { name: string, price: int }

func parsePrice(text: string) -> Result<int, string> {
    if (len(text) == 0) { return err<int, string>("empty price"); }
    return ok<int, string>(text:int);
}

func total(items: Vec<Item>) -> int {
    let mut sum = 0;
    for (let mut i = 0; i < veclen<Item>(items); i = i + 1) {
        sum = sum + get<Item>(items, i).price;
    }
    return sum;
}

func run() -> Result<int, string> {
    let mut cart = vecNew<Item>();
    cart = push<Item>(cart, Item { name: "tea", price: parsePrice("12")? });
    cart = push<Item>(cart, Item { name: "cake", price: parsePrice("30")? });
    return ok<int, string>(total(cart));
}

pub func main() -> int {
    let r = run();
    if (r.is_ok) { outln($"Total: {r.value}"); } else { outln("error: " + r.error); }
    return 0;
}
```

One file, one command: `sf run cart.sal`.

- Errors are values. `Result` and `Option` carry them, postfix `?` returns early on an error, and `match` must cover every case.
- Implement `Drop` once and files, sockets, database connections and locks are released when the value leaves scope.
- Imports use the stream header form `><module::{names};`.
- Types use PascalCase. Functions and fields can use camelCase or snake_case.

---

## Functions that cannot panic

A `total` function is checked by the compiler: no path in it may panic.

```salivo
><salivo.std.collections::{Vec, vecNew, push, tryGet};
><salivo.std.option::{unwrapOr};

total func firstOr(v: Vec<int>, fallback: int) -> int {
    return unwrapOr<int>(tryGet<int>(v, 0), fallback);
}

pub func main() -> int {
    let mut v = vecNew<int>();
    outln($"empty: {firstOr(v, 7)}");
    v = push<int>(v, 42);
    outln($"first: {firstOr(v, 7)}");
    return 0;
}
```

This prints `empty: 7`, then `first: 42`. With `get`, which panics when the index is out of range, the build stops and names the replacement:

```
SEM085: 'get' checks the index and panics when it is out of range: use tryGet, which returns an Option (first.sal, line 4, column 12)
    --> return get<int>(v, 0);
```

Running out of memory and loops that never end are outside the promise.

---

## Kiln: the backend without LLVM

Kiln is Salivo's own code generator and linker, written in Salivo. It builds executables without LLVM: its own optimizer, register allocator, instruction selection, object writers and linkers. It ships in every installer and is opt-in. LLVM remains the default backend.

Kiln builds:

- Windows x64 (PE)
- Linux x86-64 and arm64 (ELF, static musl)
- macOS arm64 (Mach-O, ad-hoc signed)

Intel Macs use the LLVM backend only.

**Select Kiln** with the environment variable `SALIVO_BACKEND=kiln`, or with `--backend kiln` on the command line:

```
SALIVO_BACKEND=kiln sf run hello.sal
sf build hello.sal --backend kiln
```

The extension has no setting for the backend. It runs its commands in a terminal named "Salivo", which inherits the environment VS Code starts in. To build with Kiln from the editor, set `SALIVO_BACKEND=kiln` in that environment.

Kiln also provides checks that need a compiler that owns the whole path from source to machine code. The command-line flags below select Kiln by themselves:

- **Capability policies** (`sf build --deny net,thread`, or `SALIVO_DENY`) make a build fail if the program can reach a capability you denied, and name the call chain that does it. `--caps FILE` (`SALIVO_CAP_MANIFEST`) lists the capabilities a program can reach. In 1.2.31, `--deny fs`, `process`, `env` and `dynload` refuse every program, because the crash handler built into each program uses those calls; a later version fixes this.
- **The resource Ledger and the machine-code certificate** (`--budget FILE`, `--certify`, or `SALIVO_BUDGET`, `SALIVO_CERTIFY`).
- **Instruction bounds** (`--sla N` or `SALIVO_SLA_INSNS`) fail the build unless Kiln proves `main` runs at most N instructions. Instructions in C code are not counted.

These work on every Kiln target.

---

## What is new in 1.2.31

The extension version matches the SDK version.

- **`total func`** marks a function that cannot panic, and the compiler checks it. New standard library functions support it: `tryGet`, `checkedDiv`, `checkedRem`, `wrappingAdd`, `wrappingSub` and `wrappingMul`.
- **The tools are written in Salivo:** `sf`, `spm`, `salivofmt`, `salivolint`, `salivodoc` and `salivo-lsp`. On macOS they no longer need Homebrew's `llvm@16`. Building for `wasm32` on a Mac still needs an LLVM with a WebAssembly target.
- **`sf check`, `sf build` and `sf run` report the same errors**, with file, line and column, also inside packages.
- **New modules:** `salivo.std.toml` and `salivo.std.jsonrpc`.
- **Fixed wrong results and crashes:**
  - Struct literals whose fields are in another order than the declaration.
  - A value stored in a vector, struct or `Option` and read after that object was gone.
  - Types named like a generic parameter (`struct T`, `enum E`).
  - `match` inside a `match` arm.
- **Fixed memory leaks:** the leak check over the test programs finds none on either backend.
- **Fixed `--deny net` on Windows,** which let some programs with network calls through.

**Check when you update:** a directory without `salivo.toml` is now an error that names the fix. Coming from 1.0, also read the breaking changes of 1.1.29 in the changelog, such as immutable `let` bindings.

The full list is in the [changelog](https://github.com/Serion89/Salivo/releases).

---

## Source and license

The compiler and Kiln source is on GitHub: **[github.com/Serion89/salivo-compiler](https://github.com/Serion89/salivo-compiler)**. It is source available under the Functional Source License (FSL-1.1-ALv2): free to read, use, modify and use commercially, except for offering a competing product or hosted service. Each release becomes open source under Apache-2.0 two years after it ships. FSL itself is not an OSI open-source license.

The standard library (`std/`) and the runtime are under Apache-2.0, so programs you build with Salivo carry no license terms from Salivo.

This extension and the SDK (from version 1.1.29) are under FSL-1.1-ALv2 (see LICENSE). It allows free use for any purpose, including commercial use, and everything you compile with Salivo belongs to you. It does not allow offering Salivo as a hosted service or selling it as a competing product without a commercial license. Each version converts to Apache-2.0 two years after its release. Versions up to 1.0.29 were released under the Business Source License 1.1 and keep those terms.

Third-party notices ship with the extension in `THIRD_PARTY_NOTICES.txt`.

---

## Maintainers

- [Sahil Bhatt (@Serion89)](https://github.com/Serion89): creator and lead maintainer.
- [@Ciel-441](https://github.com/Ciel-441): core maintainer of Salivo and Kiln (edge cases, bug finding and triage).

## Links

- Website and installers: [salivo.pages.dev](https://salivo.pages.dev)
- Releases: [github.com/Serion89/Salivo](https://github.com/Serion89/Salivo)
- Compiler and Kiln source: [github.com/Serion89/salivo-compiler](https://github.com/Serion89/salivo-compiler)
