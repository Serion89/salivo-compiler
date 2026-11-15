# Contributing to Salivo

Thanks for helping. Bug reports, fixes, tests, docs and benchmarks are all welcome.

## Before you start

- Open an issue first for anything bigger than a small fix, so the design is agreed before you write code.
- **Contributor License Agreement.** The first pull request asks you to sign a CLA through CLA Assistant. The CLA lets the project keep offering a commercial license next to the public one. Your contribution is licensed under the license of the files it changes ([LICENSE](LICENSE) for the compiler and tools, [std/LICENSE](std/LICENSE) for `std/`).

## Build and test

```bash
cargo build --release
./target/release/sf bootstrap --clean --freeze     # self-hosted compiler, three generations
cargo test -p salivo_cli                           # CLI and language integration tests
cargo test --workspace                             # everything
```

A change is ready when the tests pass with no failures. For a compiler or Kiln change, also run the Kiln checks in `compiler/custom_backend_test/tools/` that cover what you touched, and a benchmark from `benchmarks/` if it affects speed.

## Code rules

- Imports use `><`: `><salivo.std.core::{assert};`.
- Type names (structs, enums, traits) are PascalCase and never contain `_`. Function, variable and field names may use `camelCase` or `snake_case`.
- Public APIs expose clean names; internal runtime symbols (`salivo_...`) stay out of user-facing code.
- A source file starts with its `module` line, named after its path, and keeps its SPDX license header after it.
- Keep a change small and complete: one problem, its fix, its test.

## Pull requests

Describe what changed and why, name the tests you ran, and keep unrelated edits out. Use the pull request template.
