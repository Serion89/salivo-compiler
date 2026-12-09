# Salivo for Visual Studio Code

Salivo is a compiled language for native programs. Values free what they own when they leave scope, so there is no garbage collector and no manual `free`. The standard library includes a web server, SQL database clients, a browser UI framework and a game engine. This extension adds editor support for `.sal` files: language server diagnostics, one-key run, build, check, format, lint and test, syntax highlighting and snippets.

```salivo
pub func main() -> int {
    outln("Hello, Salivo!");
    return 0;
}
```

**[Download the Salivo installer from salivo.pages.dev](https://salivo.pages.dev)** (Windows, Linux, macOS Apple Silicon). The Windows installer also installs this extension.

---

## Install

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

- **Language server.** Live diagnostics, hover and go to definition from `salivo-lsp`. It starts automatically and can be turned off with `salivo.lsp.enabled`.
- **Run in one key.** `Ctrl+F5` saves and runs the active file. Compiled binaries are cached by hash, so an unchanged program starts in under 30 ms on a warm run (`salivo.enableExecCache`).
- **Build.** `Ctrl+Shift+B` compiles the active file to a standalone native executable (`sf build`).
- **Check.** `Ctrl+Shift+K` runs full type checking and syntax validation without generating code (`sf check`).
- **Format.** `Shift+Alt+F` formats the document with `salivofmt`.
- **Lint.** `Ctrl+Shift+L` runs `salivolint`.
- **Tests.** **Salivo: Run Tests** runs `spm test` for the package.
- **Syntax highlighting** for the whole language, including stream imports (`><`), string interpolation (`$"..."`), postfix modifiers such as `{name:trim:upper}`, `Drop`, and the standard library names.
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

## Kiln: the backend without LLVM

Kiln is Salivo's own code generator and linker, written in Salivo. It builds executables without LLVM: its own optimizer, register allocator, instruction selection, object writers and linkers. It ships in every 1.1.29 installer and is opt-in. LLVM remains the default backend.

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

Kiln also provides checks that need a compiler that owns the whole path from source to machine code:

- **Capability policies** (`SALIVO_DENY`, `SALIVO_CAP_MANIFEST`, or `sf build --deny ...`) make a build fail if the program can reach a capability you denied, such as network access or process spawning, and name the call chain that does it.
- **The resource Ledger and the machine-code certificate** (`SALIVO_BUDGET`, `SALIVO_CERTIFY`).

These work on every Kiln target.

---

## What is new in 1.1.29

1.1.29 is the first release of the 1.1 line. The extension version matches the SDK version.

- Kiln ships in every installer: Windows x64, Linux x86-64 and arm64, and macOS Apple Silicon.
- Optimizer work in Kiln since 1.0: register value classes, division by constants, an i64 lane vectorizer, guarded-store if-conversion, argmin and argmax loops, 32-bit narrowing of 64-bit arithmetic whose upper half is unused, and float literals folded at compile time.
- Breaking changes in the language. Check your programs when you update:
  - A plain `let` binding is immutable. Reassigning it, including `v = push<T>(v, val)`, needs `let mut`. Struct field writes through a plain `let` are rejected: declare it `let mut`.
  - A struct literal must set every field, and an enum may not declare the same variant twice.
  - Shift amounts are masked by 63, so `x << 64` is `x << 0` on both backends.
  - Every NaN prints as `nan`.
  - A stack overflow exits with code 134 and a message instead of a bare access violation.
- Fixes include generic functions whose type parameters share names with the struct they build, discarded call results being dropped at the end of the statement, `Vec` `remove`, `insert` and `swapRemove` panicking on an out-of-range index instead of corrupting memory, `:slice` clamping out-of-range bounds, and several leaks of runtime strings returned by file, graphics and network calls.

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
