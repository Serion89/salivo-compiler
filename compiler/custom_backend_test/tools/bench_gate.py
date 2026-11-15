# SPDX-License-Identifier: FSL-1.1-Apache-2.0
"""Phase 6 benchmark gate: Kiln vs LLVM -O2 on the benchmarks/ suite (Windows x64).

For each program, Stage 3 writes the .ll and its LLVM -O2 executable (the reference); the sandbox
lowers the same .ll with Kiln (`ll-obj`) and Kiln's PE linker links it. Both run N times,
alternating (min wall time each); outputs must match. Prints each ratio Kiln/LLVM and the geomean
(gate: <= 1.10).

  python compiler/custom_backend_test/tools/bench_gate.py [--runs=N] [--only=a,b] [--keep]
KILN_SALIVOC selects the Stage 3 compiler (default ~/.salivo/bin/salivoc.exe).
"""
import math
import os
import re
import subprocess
import sys
import time

sys.argv, ARGS = [sys.argv[0], "--no-build", "--native"], sys.argv[1:]
os.environ["SALIVO_KILN_LINK"] = "kiln"   # linked below by Kiln's own PE linker
import ll_diff  # noqa: E402  (shares the runtime object list and the Kiln link)

ROOT = ll_diff.ROOT
BENCH = [
    "section1_cpu/collatz", "section1_cpu/sieve", "section2_recursion/ackermann", "section2_recursion/fib",
    "section3_float/mandelbrot", "section3_float/matmul", "section3_float/nbody", "section4_memory/quicksort",
    "section4_memory/tree_alloc", "section4_memory/vec_push", "section5_hash_string/djb2_hash",
    "section5_hash_string/sha256_block", "section5_hash_string/string_concat", "section8_data/json_parse",
    "section9_compute/image_blur", "section9_compute/rle_compress", "shootout_comparison/hashmap",
]
RUNS = 3
ONLY = None
for a in ARGS:
    if a.startswith("--runs="):
        RUNS = int(a[7:])
    elif a.startswith("--only="):
        ONLY = a[7:].split(",")
WORK = os.path.join(ROOT, "target", "bench_gate")
SALIVOC = os.environ.get("KILN_SALIVOC", os.path.expanduser("~/.salivo/bin/salivoc.exe"))


def norm(out):
    # a benchmark that prints its own timing (shootout_comparison/hashmap: compute_ms=) must still compare equal
    return re.sub(rb"compute_ms=\d+", b"compute_ms=N", out)


def once(exe):
    # the child's CPU cycles on Windows (QueryProcessCycleTime, reported as Gcycles), so other load on
    # the machine counts less; wall time elsewhere, or with KILN_BENCH_WALL=1
    if os.name != "nt" or os.environ.get("KILN_BENCH_WALL") == "1":
        s = time.perf_counter()
        r = subprocess.run([exe], cwd=WORK, capture_output=True, timeout=600)
        return time.perf_counter() - s, (r.returncode, norm(r.stdout))
    import ctypes
    from ctypes import wintypes
    p = subprocess.Popen([exe], cwd=WORK, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    out, _ = p.communicate(timeout=600)
    cyc = ctypes.c_uint64(0)
    ctypes.windll.kernel32.QueryProcessCycleTime(wintypes.HANDLE(int(p._handle)), ctypes.byref(cyc))
    return cyc.value / 1e9, (p.returncode, norm(out))


def timed_pair(ref, kexe):
    """Min wall time of each over RUNS runs, alternating the two so drift in machine state
    (clock, thermals, background load) falls on both alike."""
    bl, bk, ol, ok = None, None, None, None
    for _ in range(RUNS):
        t, ol = once(ref)
        bl = t if bl is None else min(bl, t)
        t, ok = once(kexe)
        bk = t if bk is None else min(bk, t)
    return bl, ol, bk, ok


def main():
    if os.name == "nt":
        # one logical CPU (KILN_BENCH_CPU, default 2) for this process and the benchmarks it starts
        import ctypes
        k32 = ctypes.windll.kernel32
        k32.SetProcessAffinityMask(k32.GetCurrentProcess(), ctypes.c_size_t(1 << int(os.environ.get("KILN_BENCH_CPU", "2"))))
    os.makedirs(WORK, exist_ok=True)
    ratios = []
    for b in BENCH:
        name = os.path.basename(b)
        if ONLY and name not in ONLY:
            continue
        src = os.path.join(ROOT, "benchmarks", b + ".sal")
        ref = os.path.join(WORK, name + ".llvm.exe")
        env = dict(os.environ, SALIVO_SOURCE_FILE=src, SALIVO_BOOTSTRAP_OUTPUT=ref,
                   SALIVO_STAGE3_DIR=os.path.join(ROOT, "compiler", "stage3"), SALIVO_STD_DIR=os.path.join(ROOT, "std"))
        env.pop("SALIVO_BACKEND", None)
        r = subprocess.run([SALIVOC], env=env, capture_output=True, timeout=600)
        if r.returncode != 0 or not os.path.exists(ref + ".ll"):
            print("%-14s STAGE3 %s" % (name, r.stderr.decode("utf-8", "replace")[-200:].strip()))
            continue
        obj, kexe = os.path.join(WORK, name + ".obj"), os.path.join(WORK, name + ".kiln.exe")
        code, o, e = ll_diff.run([ll_diff.EXE, "ll-obj", ref + ".ll", obj], timeout=600)
        if code != 0:
            print("%-14s LOWER %s" % (name, o.strip()[:200]))
            continue
        code, o, e = ll_diff.kiln_link(obj, kexe)
        if code != 0:
            print("%-14s LINK %s" % (name, (o + e).strip()[:200]))
            continue
        tl, ol, tk, ok = timed_pair(ref, kexe)
        if ol != ok:
            print("%-14s MISMATCH" % name)
            continue
        ratios.append(tk / tl)
        print("%-14s llvm %7.3fs  kiln %7.3fs  %.2fx" % (name, tl, tk, tk / tl))
    if ratios:
        g = math.exp(sum(math.log(x) for x in ratios) / len(ratios))
        print("geomean %.3fx over %d (gate <= 1.10)" % (g, len(ratios)))


if __name__ == "__main__":
    main()
