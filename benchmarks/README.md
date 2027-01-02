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

Measured on 2027-01-02 on a Windows 11 laptop (Ryzen 7 7840HS) with Salivo 1.3.36. Suite `bench50`, 11 runs, pinned to one core.

- **Kiln against LLVM:** Kiln's code takes 0.87x the time of LLVM's (geometric mean over the 39 programs that run for 0.5 ms or longer). 9 of them are more than 3% slower on Kiln; the worst is `44_levenshtein` with 1.33x.
- Kiln and LLVM printed the same result in all 50 programs.

Times are the minimum of the runs in milliseconds, lower is better. The runner also prints a C column. It is not shown here, because not every C reference does exactly the same work as its Salivo program.

| Program | LLVM | Kiln |
| :--- | ---: | ---: |
| `01_intarith` | 1.56 | 0.00 |
| `02_collatz` | 416.15 | 322.17 |
| `03_sieve` | 10.38 | 11.53 |
| `04_bitwise` | 28.44 | 28.19 |
| `05_fib` | 187.76 | 141.01 |
| `06_ackermann` | 112.97 | 108.52 |
| `07_tak` | 0.06 | 0.00 |
| `08_float_poly` | 10.00 | 9.90 |
| `09_mandelbrot` | 612.45 | 644.09 |
| `10_nbody` | 4.53 | 4.52 |
| `11_matmul` | 2.01 | 1.84 |
| `12_quicksort` | 8.59 | 8.81 |
| `13_heapsort` | 6.03 | 3.44 |
| `14_binary_search` | 210.99 | 197.50 |
| `15_sha256` | 0.89 | 0.95 |
| `16_djb2_hash` | 0.03 | 0.03 |
| `17_crc32` | 33.53 | 16.72 |
| `18_string_concat` | 0.55 | 0.53 |
| `19_case_conv` | 0.67 | 0.48 |
| `20_tree_alloc` | 1.99 | 1.88 |
| `21_vec_push` | 4.85 | 5.17 |
| `22_mem_scan` | 1.42 | 1.39 |
| `23_concurrency` | 0.15 | 0.16 |
| `24_channels` | 2.88 | 3.08 |
| `25_fanout_fanin` | 15.91 | 0.10 |
| `26_rle` | 0.45 | 0.35 |
| `27_image_blur` | 0.17 | 0.15 |
| `28_json` | 0.31 | 0.31 |
| `29_db_hashmap` | 8.02 | 6.81 |
| `30_ring_buffer` | 0.63 | 0.54 |
| `31_monte_carlo` | 18.20 | 19.92 |
| `32_fft` | 0.58 | 0.60 |
| `33_rk4` | 13.22 | 10.94 |
| `34_prng_lcg` | 41.79 | 41.60 |
| `35_dot_product` | 4.47 | 4.45 |
| `36_base64` | 2.16 | 1.96 |
| `37_caesar` | 1.91 | 1.74 |
| `38_word_freq` | 0.31 | 0.33 |
| `39_matrix_transpose` | 13.66 | 13.20 |
| `40_bubble_sort` | 8.51 | 8.51 |
| `41_merge_sort` | 1.57 | 1.43 |
| `42_bfs_graph` | 0.05 | 0.06 |
| `43_dijkstra` | 13.54 | 6.01 |
| `44_levenshtein` | 0.76 | 1.01 |
| `45_huffman_freq` | 4.39 | 2.52 |
| `46_vector_norm` | 4.95 | 5.97 |
| `47_stack_churn` | 1.78 | 1.21 |
| `48_lru_cache` | 20.03 | 9.00 |
| `49_kahan_sum` | 25.17 | 25.18 |
| `50_state_machine` | 17.93 | 8.81 |

The README of the [Salivo repository](https://github.com/Serion89/Salivo#performance) compares 14 programs with C, Rust, Zig and Go.
