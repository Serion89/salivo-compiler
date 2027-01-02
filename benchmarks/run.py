#!/usr/bin/env python3
# SPDX-License-Identifier: FSL-1.1-ALv2
"""Kiln against LLVM (and against C where a reference exists) on the Salivo benchmark suites.

    python benchmarks/run.py [--suite bench50|bench100|gate|speed] [--runs 11] [--cpu N] [--only a,b] [--no-c]

Method (adapted from the runner the Kiln speed gates used):
- every program is built twice with `sf build --opt-level aggressive --native`, once per backend (llvm, kiln),
  and, when `<name>.c` sits next to it, once with the C compiler at -O2;
- the benchmark process runs pinned to one logical CPU at high priority;
- one warm-up run per binary, then RUNS rounds; each round runs every binary once, and the order rotates so
  drift falls on all of them;
- a program's time is the minimum over the rounds. bench programs print `[RESULT] Compute: X ms`, which is
  used; programs without that line are timed from process start to exit;
- Kiln and LLVM outputs must be identical, else the row is flagged and left out of the geomean;
- rows under --min-ms (default 0.5) are shown but left out of the geomean (timer resolution).

Suites: bench100 (benchmarks/bench100, 100 programs; 01-50 also have C/Go/Rust/Zig references), bench50 (the
first 50), gate (the 17 programs of compiler/custom_backend_test/tools/bench_gate.py), speed (benchmarks/speed:
runtime micro-benchmarks that print `metric: microseconds`; compared metric by metric).
Environment: SALIVO_SF names the sf binary (default: sf on PATH), CC the C compiler (default clang, gcc or cc).
"""
import argparse
import ctypes
import hashlib
import json
import math
import os
import re
import shutil
import statistics
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
GATE = ["section1_cpu/collatz", "section1_cpu/sieve", "section2_recursion/ackermann", "section2_recursion/fib",
        "section3_float/mandelbrot", "section3_float/matmul", "section3_float/nbody", "section4_memory/quicksort",
        "section4_memory/tree_alloc", "section4_memory/vec_push", "section5_hash_string/djb2_hash",
        "section5_hash_string/sha256_block", "section5_hash_string/string_concat", "section8_data/json_parse",
        "section9_compute/image_blur", "section9_compute/rle_compress", "shootout_comparison/hashmap"]
BACKENDS = ("llvm", "kiln")
COMPUTE = re.compile(r"\[RESULT\]\s*Compute:\s*([\d.]+)\s*ms,?\s*")
METRIC = re.compile(r"^\s*([A-Za-z0-9_ .-]+?):\s*(\d+)\s*$")
EXE = ".exe" if os.name == "nt" else ""


def pin(cpu):
    """One logical CPU, high priority (inherited by the benchmark processes)."""
    if os.name == "nt":
        k32 = ctypes.windll.kernel32
        k32.SetProcessAffinityMask(k32.GetCurrentProcess(), ctypes.c_size_t(1 << cpu))
        k32.SetPriorityClass(k32.GetCurrentProcess(), 0x80)  # HIGH_PRIORITY_CLASS
    else:
        try:
            os.sched_setaffinity(0, {cpu})
            os.nice(-10)
        except (OSError, AttributeError):
            print("note: could not pin or raise priority; numbers are noisier", file=sys.stderr)


def programs(suite, only):
    if suite in ("bench50", "bench100"):
        found = sorted((HERE / "bench100").glob("*.sal"))
        if suite == "bench50":
            found = [p for p in found if int(p.stem.split("_")[0]) <= 50]
    elif suite == "gate":
        found = [HERE / (g + ".sal") for g in GATE]
    else:
        found = sorted((HERE / "speed").glob("bench_*.sal"))
    if only:
        found = [p for p in found if any(o in p.as_posix() for o in only)]
    return found


def build_salivo(sf, src, backend, out):
    wd = out / backend / (src.parent.name + "__" + src.stem)
    wd.mkdir(parents=True, exist_ok=True)
    p = subprocess.run([sf, "build", "--opt-level", "aggressive", "--native", "--backend", backend, str(src)],
                       capture_output=True, text=True, cwd=wd, timeout=900)
    exe = wd / "build" / (src.stem + EXE)
    if p.returncode != 0 or not exe.exists():
        return None, (p.stdout + p.stderr)[-300:]
    return exe, "\n".join(l for l in (p.stdout + p.stderr).splitlines() if l.startswith("note:"))


def build_c(cc, src, out):
    c = src.with_suffix(".c")
    if not cc or not c.exists():
        return None
    exe = out / "c" / (src.parent.name + "__" + src.stem + EXE)
    exe.parent.mkdir(parents=True, exist_ok=True)
    p = subprocess.run([cc, "-O2", str(c), "-o", str(exe)] + ([] if os.name == "nt" else ["-lm"]), capture_output=True, text=True)
    return exe if p.returncode == 0 and exe.exists() else None


def run_once(exe):
    """(ms, exit code, output digest, metrics)."""
    start = time.perf_counter()
    p = subprocess.run([str(exe)], capture_output=True, text=True, timeout=600, cwd=exe.parent)
    wall = (time.perf_counter() - start) * 1000
    m = COMPUTE.search(p.stdout)
    # some programs also print the elapsed nanoseconds, which differ in every run
    rest = re.sub(r",?\s*ns: \d+", "", COMPUTE.sub("", p.stdout)).strip()
    metrics = {}
    for line in p.stdout.splitlines():
        mm = METRIC.match(line)
        if mm:
            metrics[mm.group(1).strip()] = int(mm.group(2))
    return (float(m.group(1)) if m else wall), p.returncode, hashlib.md5(rest.encode()).hexdigest()[:12], metrics


def measure(exes, runs):
    """exes: {label: path}. Min time per label over interleaved rounds, plus the set of output digests."""
    for e in exes.values():
        run_once(e)  # warm-up: file cache
    times = {k: [] for k in exes}
    digests = {k: set() for k in exes}
    metrics = {k: [] for k in exes}
    labels = list(exes)
    for r in range(runs):
        for k in labels[r % len(labels):] + labels[:r % len(labels)]:
            ms, code, digest, m = run_once(exes[k])
            times[k].append(ms)
            digests[k].add((code, digest))
            metrics[k].append(m)
    return times, digests, metrics


def geomean(xs):
    return math.exp(sum(math.log(x) for x in xs) / len(xs)) if xs else float("nan")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--suite", default="bench50", choices=["bench50", "bench100", "gate", "speed"])
    ap.add_argument("--runs", type=int, default=11)
    ap.add_argument("--cpu", type=int, default=min(2, (os.cpu_count() or 1) - 1))
    ap.add_argument("--only", default="", help="comma separated substrings of the program path")
    ap.add_argument("--out", default=str(HERE / "out"))
    ap.add_argument("--min-ms", type=float, default=0.5)
    ap.add_argument("--no-c", action="store_true")
    a = ap.parse_args()
    sf = os.environ.get("SALIVO_SF") or shutil.which("sf")
    if not sf:
        sys.exit("sf not found: put it on PATH or set SALIVO_SF")
    cc = None if a.no_c else os.environ.get("CC") or shutil.which("clang") or shutil.which("gcc") or shutil.which("cc")
    out = Path(a.out)
    pin(a.cpu)
    rows, ratios, bad = [], [], []
    speed = a.suite == "speed"
    print("%-34s %10s %10s %10s %9s %8s" % ("program" if not speed else "program / metric", "llvm ms", "kiln ms", "c ms", "kiln/llvm", "kiln/c"))
    for src in programs(a.suite, [o for o in a.only.split(",") if o]):
        name = src.parent.name + "/" + src.stem
        exes, notes = {}, []
        for b in BACKENDS:
            exe, note = build_salivo(sf, src, b, out)
            if exe is None:
                notes.append("%s build failed: %s" % (b, note))
            else:
                exes[b] = exe
                if note:
                    notes.append("%s: %s" % (b, note))
        if len(exes) < 2:
            print("%-34s SKIPPED %s" % (name, " | ".join(notes)))
            bad.append(name)
            continue
        c = None if speed else build_c(cc, src, out)
        if c:
            exes["c"] = c
        times, digests, metrics = measure(exes, a.runs)
        match = digests["llvm"] == digests["kiln"] and len(digests["llvm"]) == 1
        if not match:
            bad.append(name)
        if speed:  # per metric: min over the rounds
            for k in sorted(metrics["llvm"][0]):
                lm = min(m.get(k, 1 << 60) for m in metrics["llvm"])
                km = min(m.get(k, 1 << 60) for m in metrics["kiln"])
                r = km / lm if lm else float("nan")
                print("%-34s %10d %10d %10s %9.3f %8s%s" % (name[:20] + " " + k[:12], lm, km, "", r, "", "" if match else "  OUTPUT MISMATCH"))
                if match and lm > 0:
                    ratios.append(r)
                rows.append({"program": name, "metric": k, "llvm_us": lm, "kiln_us": km, "ratio": r, "match": match})
            continue
        t = {k: min(v) for k, v in times.items()}
        r = t["kiln"] / t["llvm"] if t["llvm"] else float("nan")
        rc = t["kiln"] / t["c"] if t.get("c") else float("nan")
        counted = match and t["llvm"] >= a.min_ms and t["kiln"] >= a.min_ms
        if counted:
            ratios.append(r)
        print("%-34s %10.3f %10.3f %10s %9.3f %8s%s%s" % (name, t["llvm"], t["kiln"], "%.3f" % t["c"] if "c" in t else "-", r,
                                                         "%.3f" % rc if "c" in t else "-", "" if match else "  OUTPUT MISMATCH",
                                                         "" if counted or not match else "  (under min-ms)"), flush=True)
        rows.append({"program": name, "llvm_ms": t["llvm"], "kiln_ms": t["kiln"], "c_ms": t.get("c"), "ratio": r,
                     "ratio_c": rc, "match": match, "notes": notes})
    print("\ngeomean kiln/llvm: %.4f over %d rows (%d runs, min of runs, cpu %d)" % (geomean(ratios), len(ratios), a.runs, a.cpu))
    if bad:
        print("mismatch or failed: " + ", ".join(bad))
    out.mkdir(parents=True, exist_ok=True)
    (out / ("results_%s.json" % a.suite)).write_text(json.dumps({"suite": a.suite, "runs": a.runs, "rows": rows,
                                                                  "geomean": geomean(ratios)}, indent=1), encoding="utf-8")
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
