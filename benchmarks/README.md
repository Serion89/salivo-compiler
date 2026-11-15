# Benchmarks

Every performance claim for Kiln (Salivo's own code generator) has to survive someone rerunning it. This directory holds the programs and the runner.

## Suites

| Suite | Programs | What it is |
| :--- | :--- | :--- |
| `bench100` | `bench100/NN_name.sal`, 100 programs | Integer, float, string, memory, graph, sorting, hashing and DP kernels. Programs 01-50 also have C, Go, Rust and Zig references (`.c`, `.go`, `.rs`, `.zig`). Each prints `[RESULT] Compute: X ms, ...` around its hot loop. |
| `bench50` | programs 01-50 of `bench100` | The suite the C references cover. |
| `gate` | `section*/`, `shootout_comparison/` | The 17 programs of `compiler/custom_backend_test/tools/bench_gate.py`. Some have C, C++, Rust, Go, Zig, C# and JavaScript versions next to them. |
| `speed` | `speed/bench_*.sal` | Runtime micro-benchmarks (compression, crypto, graphics, shims, sync). Each prints `metric: microseconds` lines. |

`multi_language/` and `section0_startup/` hold smaller cross-language samples.

## Running

Install the SDK or build from source (see the top-level README) so that `sf` is on `PATH` (or set `SALIVO_SF`), and have `clang`, `gcc` or `cc` available for the C references (or set `CC`; `--no-c` skips them).

```bash
python benchmarks/run.py --suite bench50      # Kiln vs LLVM vs C, 50 programs
python benchmarks/run.py --suite bench100
python benchmarks/run.py --suite gate
python benchmarks/run.py --suite speed
python benchmarks/run.py --suite bench50 --only 17_crc32,45_huffman --runs 21
```

The C references of `bench100` use the Windows high-resolution timer, so the C column is filled on Windows only.

## Method

- Each program is built by `sf build --opt-level aggressive --native --backend llvm` and `--backend kiln`; the C reference with the C compiler at `-O2`.
- The runner pins itself to one logical CPU (`--cpu`, default 2) and runs at high priority; the benchmark processes inherit both.
- One warm-up run per binary. Then 11 rounds (`--runs`); each round runs every binary once and the order rotates between rounds.
- A program's time is the **minimum** over the rounds (its own `Compute` time, or process wall time when it prints none).
- The output of the Kiln and the LLVM build must be identical. A mismatch is flagged and the program is left out of the geomean; the exit code is then non-zero.
- Programs under 0.5 ms (`--min-ms`) are listed but left out of the geomean: the timer resolution is too coarse for them.
- The runner prints the table, the geometric mean of Kiln/LLVM, and writes `benchmarks/out/results_<suite>.json`.

For the cleanest numbers, close other programs and keep the machine on mains power. `compiler/custom_backend_test/tools/bench_gate.py` is the older gate for the `gate` programs; it measures CPU cycles instead of time and checks the Kiln linker path directly.

## Results

TBD: filled at release.

| Suite | Kiln / LLVM geomean | Programs slower than 1.03x | Date, machine |
| :--- | :--- | :--- | :--- |
| bench50 | TBD | TBD | TBD |
| bench100 | TBD | TBD | TBD |
| gate | TBD | TBD | TBD |
| speed | TBD | TBD | TBD |
