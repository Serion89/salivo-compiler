#!/usr/bin/env python3
# SPDX-License-Identifier: FSL-1.1-Apache-2.0
"""Salivo Stage 36.1 certification driver - multi-threaded async I/O runtime.

Builds the self-hosted compiler chain (C0 -> C1 -> C2 -> C3), compiles every Stage 36.1 test,
example and benchmark with C2 (never falling back to the host compiler), runs them, verifies the
runtime ABI and the release bundle, and writes a machine-readable verification report whose
verdict is derived only from the gate results.

usage:
  python scripts/stage36_1.py                 full certification
  python scripts/stage36_1.py --skip-bootstrap  reuse target/bootstrap_s361 (C2/C3 must exist)
  python scripts/stage36_1.py --stress-runs N  repetitions of the stress program (default 20)
  python scripts/stage36_1.py --write-manifests   regenerate STAGE_36_1_ABI_MANIFEST.json and
                                                 STAGE_36_1_MANIFEST.json after an intended change
  python scripts/stage36_1.py --gen-stubs      regenerate salivo_aio_unsupported.inc from the ABI

Exit status 0 only when every mandatory gate passed.
"""
import argparse
import gzip
import hashlib
import io
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SRC = os.path.join(ROOT, "crates", "salivo_backend", "src")
BOOT = os.path.join(ROOT, "target", "bootstrap_s361")
OUT = os.path.join(ROOT, "target", "stage36_1")
IS_WIN = os.name == "nt"
EXE = ".exe" if IS_WIN else ""
if IS_WIN:
    TARGET_OS, TRIPLE = "windows", "x86_64-pc-windows-msvc"
elif sys.platform == "darwin":
    TARGET_OS = "macos"
    TRIPLE = "arm64-apple-darwin" if os.uname().machine == "arm64" else "x86_64-apple-darwin"
else:
    TARGET_OS, TRIPLE = "linux", "x86_64-unknown-linux-gnu"
C0 = os.path.join(ROOT, "target", "release", "sf" + EXE)
C2 = os.path.join(BOOT, "salivoc_gen2" + EXE)
C3 = os.path.join(BOOT, "salivoc_gen3" + EXE)
ABI_DEF = os.path.join(SRC, "salivo_aio_abi.def")
ABI_MANIFEST = os.path.join(ROOT, "STAGE_36_1_ABI_MANIFEST.json")
STAGE_MANIFEST = os.path.join(ROOT, "STAGE_36_1_MANIFEST.json")
REPORT = os.path.join(ROOT, "STAGE_36_1_VERIFICATION_REPORT.json")
STUBS = os.path.join(SRC, "salivo_aio_unsupported.inc")
IMPLEMENTATION_VERSION = "36.1.0"

RUNTIME_SOURCES = [
    "crates/salivo_backend/src/salivo_aio_abi.def",
    "crates/salivo_backend/src/salivo_aio_runtime.c",
    "crates/salivo_backend/src/salivo_aio_sys_win32.inc",
    "crates/salivo_backend/src/salivo_aio_io_win32.inc",
    "crates/salivo_backend/src/salivo_aio_unsupported.inc",
    "crates/salivo_backend/src/salivo_aio_http.inc",
    "crates/salivo_backend/src/salivo_task_runtime.c",
]
TESTS = ["smoke", "runtime_core", "timers_channels", "net", "files", "negative", "stress", "idle",
         "async_await", "features", "raii", "extreme"]
COMPILE_FAIL_TESTS = {"negative_compile_await": ["SEM022", "Type mismatch"]}
EXAMPLES = ["tcp_echo_server", "tcp_client", "udp_server", "udp_client", "file_copy", "timer_demo",
            "channel_pipeline", "cancellable_task", "timeout_operation"]
BENCHMARKS = ["bench_fanout", "bench_timers", "bench_tcp_echo", "bench_channels", "bench_mixed"]
REQUIRED_FILES = RUNTIME_SOURCES + [
    "crates/salivo_common/src/aio_abi.rs",
    "std/runtime.sal",
    "compiler/stage3/semantic.sal",
    "compiler/stage3/backend.sal",
    "docs/STAGE_36_1_RUNTIME.md",
    "scripts/stage36_1.py",
    STAGE_MANIFEST.replace(ROOT + os.sep, ""),
    ABI_MANIFEST.replace(ROOT + os.sep, ""),
] + ["tests/stage36_1/%s.sal" % t for t in TESTS + list(COMPILE_FAIL_TESTS)] \
  + ["examples/stage36_1/%s.sal" % e for e in EXAMPLES] \
  + ["benchmarks/stage36_1/%s.sal" % b for b in BENCHMARKS]


def rel(p):
    return os.path.relpath(p, ROOT).replace("\\", "/")


def sha256_file(p):
    h = hashlib.sha256()
    with open(p, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest().upper()


def sha256_bytes(b):
    return hashlib.sha256(b).hexdigest().upper()


def canonical_json(obj):
    return json.dumps(obj, sort_keys=True, indent=2, ensure_ascii=False) + "\n"


NET_HEAVY = {"net", "stress", "extreme", "features", "raii", "smoke", "bench_tcp_echo", "bench_mixed",
             "tcp_echo_server", "tcp_client"}


def time_wait_count():
    try:
        out = subprocess.run(["netstat", "-an"], capture_output=True, timeout=60).stdout.decode("utf-8", "replace")
        return sum(1 for l in out.splitlines() if "TIME_WAIT" in l or "TIME-WAIT" in l)
    except Exception:
        return 0


def wait_for_ports(limit=4000, max_wait=300):
    """Closed client connections hold an ephemeral port in TIME_WAIT for minutes, and the OS range
    is 16384 ports; a certification opens tens of thousands of connections. Pace network-heavy
    programs so the suite never exceeds that OS budget."""
    t0 = time.time()
    while time_wait_count() > limit and time.time() - t0 < max_wait:
        time.sleep(5)


def run(cmd, timeout, env=None, cwd=ROOT):
    """Runs a command; returns (exit_code or None on timeout, combined output)."""
    try:
        p = subprocess.run(cmd, cwd=cwd, env=env, capture_output=True, timeout=timeout)
        out = (p.stdout + p.stderr).decode("utf-8", "replace")
        return p.returncode, out
    except subprocess.TimeoutExpired as e:
        out = ((e.stdout or b"") + (e.stderr or b"")).decode("utf-8", "replace")
        return None, out + "\n[TIMEOUT after %ss]" % timeout


# ------------------------------------------------------------------------------------------
# ABI: parse the canonical definition, check it against the C sources, build the manifest
# ------------------------------------------------------------------------------------------
def parse_abi_def():
    version, errors, fns = None, {}, []
    for line in open(ABI_DEF, encoding="utf-8"):
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        if line.startswith("@abi_version"):
            version = int(line.split()[1])
        elif line.startswith("@errors"):
            for item in line.split(None, 1)[1].split(","):
                code, name = item.split(":")
                errors[name] = int(code)
        else:
            cols = line.split("|")
            if len(cols) != 7:
                raise ValueError("malformed ABI line: " + line)
            fns.append({
                "intrinsic": cols[0], "symbol": cols[1], "return": cols[2],
                "params": [p for p in cols[3].split(",") if p],
                "blocking": cols[4], "thread_safety": cols[5], "ownership": cols[6],
            })
    return version, errors, fns


C_DEF_RE = re.compile(r"^(int64_t|char\*)\s+(salivo_aio_\w+)\(([^)]*)\)\s*\{", re.M)


def c_type_to_abi(t):
    t = t.strip()
    if t == "void" or t == "":
        return None
    if t.startswith("int64_t"):
        return "int"
    if t.startswith("const char*") or t.startswith("char*"):
        return "string"
    return "UNSUPPORTED(%s)" % t


def c_definitions(files):
    defs = {}
    for f in files:
        text = open(os.path.join(ROOT, f), encoding="utf-8").read()
        for m in C_DEF_RE.finditer(text):
            params = [c_type_to_abi(p) for p in m.group(3).split(",")]
            defs[m.group(2)] = {"return": c_type_to_abi(m.group(1)), "params": [p for p in params if p]}
    return defs


def generate_stubs(fns):
    out = ["/* Salivo Stage 36.1 async runtime - platforms without a backend.",
           " *",
           " * Platforms without a Stage 36.1 backend (Windows IOCP, POSIX epoll/poll). Every entry point here fails with",
           " * Unsupported (-12) so a program on another platform fails clearly instead of silently",
           " * running a fake runtime. Generated from salivo_aio_abi.def (scripts/stage36_1.py --gen-stubs).",
           " */", "#include <stdio.h>", "",
           "static int64_t sa_unsupported(void) {\n    static int warned;\n    if (!warned) {\n        warned = 1;\n"
           "        fprintf(stderr, \"[salivo-aio] async runtime backend not available on this platform (Stage 36.1 backends: Windows, Linux, macOS)\\n\");\n"
           "    }\n    return -12;\n}\n"]
    for f in fns:
        args = ", ".join(("const char* a%d" if p == "string" else "int64_t a%d") % i for i, p in enumerate(f["params"])) or "void"
        uses = " ".join("(void)a%d;" % i for i in range(len(f["params"])))
        if f["return"] == "string":
            out.append('char* %s(%s) { %s sa_unsupported(); return (char*)"Unsupported"; }' % (f["symbol"], args, uses))
        else:
            out.append("int64_t %s(%s) { %s return sa_unsupported(); }" % (f["symbol"], args, uses))
    return "\n".join(out) + "\n"


def abi_consistency():
    """Every ABI function is defined by the Windows backend with the declared signature, no
    undeclared salivo_aio_* symbol is exported, the unsupported stubs match, and std/runtime.sal
    only calls declared intrinsics. Returns (ok, problems)."""
    version, errors, fns = parse_abi_def()
    problems = []
    win = c_definitions(["crates/salivo_backend/src/salivo_aio_runtime.c",
                         "crates/salivo_backend/src/salivo_aio_io_win32.inc",
                         "crates/salivo_backend/src/salivo_aio_http.inc"])
    stubs = c_definitions(["crates/salivo_backend/src/salivo_aio_unsupported.inc"])
    declared = {f["symbol"] for f in fns}
    for f in fns:
        for label, table in (("windows backend", win), ("unsupported stubs", stubs)):
            d = table.get(f["symbol"])
            if not d:
                problems.append("%s: %s not defined" % (label, f["symbol"]))
            elif d["return"] != f["return"] or d["params"] != f["params"]:
                problems.append("%s: %s signature %s(%s) != ABI %s(%s)" % (
                    label, f["symbol"], d["return"], ",".join(d["params"]), f["return"], ",".join(f["params"])))
    for sym in sorted(set(win) - declared):
        problems.append("windows backend exports undeclared ABI symbol " + sym)
    if open(STUBS, encoding="utf-8").read() != generate_stubs(fns):
        problems.append("salivo_aio_unsupported.inc is out of date with the ABI definition")
    used = set(re.findall(r"\b(rtaio\w+)\s*\(", open(os.path.join(ROOT, "std", "runtime.sal"), encoding="utf-8").read()))
    for name in sorted(used - {f["intrinsic"] for f in fns}):
        problems.append("std/runtime.sal calls undeclared intrinsic " + name)
    if version is None or not errors:
        problems.append("ABI definition lacks @abi_version or @errors")
    return not problems, problems


def build_abi_manifest(layouts):
    version, errors, fns = parse_abi_def()
    stage3 = json.load(open(os.path.join(ROOT, "STAGE_3_MANIFEST.json"), encoding="utf-8"))
    frozen = stage3["frozen_abi"]
    body = {
        "manifest": "Salivo Stage 36.1 runtime ABI",
        "runtime_abi_version": version,
        "source": "crates/salivo_backend/src/salivo_aio_abi.def",
        "base_abi": {
            "stage": "35.4",
            "calling_convention": frozen["calling_convention"],
            "alignment": frozen["alignment"],
        },
        "scalar_types": {
            "int": {"llvm": "i64", "size_bytes": 8, "align_bytes": 8},
            "string": {"llvm": "ptr", "size_bytes": 8, "align_bytes": 8,
                       "meaning": "NUL-terminated UTF-8, borrowed for the call unless the function says otherwise"},
        },
        "handles": "every runtime object crosses the ABI as an i64 handle: generation << 24 | (slot + 1); "
                   "stale or wrong-kind handles fail with InvalidHandle/InvalidArgument",
        "error_codes": errors,
        "functions": fns,
        "salivo_layouts": layouts,
        "platform_abi": {
            "x86_64-pc-windows-msvc": {"backend": "IOCP reactor + fibers", "platform_abi_version": 1, "status": "supported"},
            "x86_64-unknown-linux-gnu": {"backend": "epoll reactor + ucontext fibers", "platform_abi_version": 1, "status": "supported; certified by running scripts/stage36_1.py on Linux"},
            "arm64-apple-darwin": {"backend": "poll(2) reactor + ucontext fibers", "platform_abi_version": 1, "status": "implemented; certified by running scripts/stage36_1.py on macOS (CI)"},
        },
    }
    body["fingerprint_sha256"] = sha256_bytes(canonical_json(body).encode("utf-8"))
    return body


def verify_abi_manifest(manifest, expected):
    """A manifest is valid only if it equals the regenerated one and its fingerprint matches."""
    body = {k: v for k, v in manifest.items() if k != "fingerprint_sha256"}
    if manifest.get("fingerprint_sha256") != sha256_bytes(canonical_json(body).encode("utf-8")):
        return False, "fingerprint does not match manifest contents"
    if canonical_json(manifest) != canonical_json(expected):
        return False, "manifest differs from the ABI regenerated from canonical sources"
    return True, "manifest matches canonical sources"


LAYOUT_TYPES = ["Runtime", "Task", "Channel", "TcpListener", "TcpStream", "UdpSocket", "AsyncFile", "Buffer", "Datagram"]


def layout_probe_source():
    lines = ["module main;", "",
             "><salivo.std.mem::{size_of, align_of};",
             "><salivo.std.runtime::{%s};" % ", ".join(LAYOUT_TYPES), "",
             "pub func main() -> int {"]
    for t in LAYOUT_TYPES:
        lines.append('    outln($"LAYOUT %s {size_of<%s>()} {align_of<%s>()}");' % (t, t, t))
    lines += ["    return 0;", "}", ""]
    return "\n".join(lines)


# ------------------------------------------------------------------------------------------
# Compilation with an explicit, recorded compiler generation (no fallback)
# ------------------------------------------------------------------------------------------
def compile_c2(src, out):
    env = dict(os.environ)
    env.pop("SALIVO_RT_OBJ", None)
    env.update({"SALIVO_SOURCE_FILE": src, "SALIVO_BOOTSTRAP_OUTPUT": out,
                "SALIVO_STAGE3_DIR": os.path.join(ROOT, "compiler", "stage3"),
                "SALIVO_TARGET_OS": TARGET_OS, "SALIVO_TARGET_TRIPLE": TRIPLE})
    if IS_WIN:
        env["PATH"] = env.get("PATH", "") + os.pathsep + r"C:\Program Files\LLVM\bin"
    if os.path.exists(out):
        os.remove(out)
    code, text = run([C2], 600, env=env)
    return code == 0 and os.path.exists(out), text


def compile_c0(src, out_dir):
    """Host compiler build (used only for the cross-generation comparison, never for certification)."""
    code, text = run([C0, "build", os.path.basename(src)], 600, cwd=out_dir)
    exe = os.path.join(out_dir, "build", os.path.splitext(os.path.basename(src))[0] + EXE)
    return code == 0 and os.path.exists(exe), exe, text


# ------------------------------------------------------------------------------------------
# Release bundle
# ------------------------------------------------------------------------------------------
def bundle_members(c2_exe):
    members = [("compiler/salivoc_gen2.exe", c2_exe)]
    for f in RUNTIME_SOURCES + ["std/runtime.sal", "docs/STAGE_36_1_RUNTIME.md",
                                 rel(ABI_MANIFEST), rel(STAGE_MANIFEST), "scripts/stage36_1.py"]:
        members.append((f, os.path.join(ROOT, f)))
    for t in TESTS + list(COMPILE_FAIL_TESTS):
        members.append(("tests/stage36_1/%s.sal" % t, os.path.join(ROOT, "tests", "stage36_1", t + ".sal")))
    for e in EXAMPLES:
        members.append(("examples/stage36_1/%s.sal" % e, os.path.join(ROOT, "examples", "stage36_1", e + ".sal")))
    for b in BENCHMARKS:
        members.append(("benchmarks/stage36_1/%s.sal" % b, os.path.join(ROOT, "benchmarks", "stage36_1", b + ".sal")))
    members.append(("test_metadata.json", os.path.join(OUT, "test_metadata.json")))
    return sorted(members)


def build_bundle(path, members, epoch):
    raw = io.BytesIO()
    with tarfile.open(fileobj=raw, mode="w", format=tarfile.PAX_FORMAT) as tar:
        for name, src in members:
            data = open(src, "rb").read()
            info = tarfile.TarInfo("salivo-stage36.1/" + name)
            info.size = len(data)
            info.mtime = epoch
            info.mode = 0o755 if name.endswith(".exe") else 0o644
            info.uid = info.gid = 0
            info.uname = info.gname = ""
            tar.addfile(info, io.BytesIO(data))
    with open(path, "wb") as f:
        with gzip.GzipFile(filename="", mode="wb", fileobj=f, mtime=epoch) as gz:
            gz.write(raw.getvalue())
    return sha256_file(path)


def verify_bundle(path, members, c2_sha):
    problems = []
    expected = {"salivo-stage36.1/" + n: sha256_file(s) for n, s in members}
    with tarfile.open(path, "r:gz") as tar:
        got = {}
        for m in tar.getmembers():
            got[m.name] = sha256_bytes(tar.extractfile(m).read())
    if set(got) != set(expected):
        problems.append("member set differs: missing %s extra %s" % (sorted(set(expected) - set(got)), sorted(set(got) - set(expected))))
    for n in sorted(set(got) & set(expected)):
        if got[n] != expected[n]:
            problems.append("hash mismatch for " + n)
    if got.get("salivo-stage36.1/compiler/salivoc_gen2.exe") != c2_sha:
        problems.append("bundled compiler is not the C2 used for certification")
    man = json.load(open(STAGE_MANIFEST, encoding="utf-8"))
    for f, h in man["files"].items():
        key = "salivo-stage36.1/" + f
        if key in got and got[key] != h:
            problems.append("stage manifest hash disagrees with bundled " + f)
    abi = json.load(open(ABI_MANIFEST, encoding="utf-8"))
    if man["runtime_abi_fingerprint"] != abi["fingerprint_sha256"]:
        problems.append("stage manifest ABI fingerprint disagrees with the ABI manifest")
    return not problems, problems


def build_stage_manifest(abi):
    files = {}
    for f in RUNTIME_SOURCES + ["std/runtime.sal", "docs/STAGE_36_1_RUNTIME.md"] + \
            ["tests/stage36_1/%s.sal" % t for t in TESTS + list(COMPILE_FAIL_TESTS)] + \
            ["examples/stage36_1/%s.sal" % e for e in EXAMPLES] + \
            ["benchmarks/stage36_1/%s.sal" % b for b in BENCHMARKS]:
        files[f] = sha256_file(os.path.join(ROOT, f))
    return {
        "stage": "36.1",
        "title": "Multi-threaded Async I/O Runtime",
        "implementation_version": IMPLEMENTATION_VERSION,
        "runtime_abi_version": abi["runtime_abi_version"],
        "runtime_abi_fingerprint": abi["fingerprint_sha256"],
        "public_module": "salivo.std.runtime",
        "supported_platforms": ["x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu", "arm64-apple-darwin"],
        "certification_compiler": "C2 (compiler/stage3 built by C1)",
        "files": files,
    }


# ------------------------------------------------------------------------------------------
# Driver
# ------------------------------------------------------------------------------------------
def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--skip-bootstrap", action="store_true")
    ap.add_argument("--stress-runs", type=int, default=20)
    ap.add_argument("--extreme-runs", type=int, default=5)
    ap.add_argument("--write-manifests", action="store_true")
    ap.add_argument("--gen-stubs", action="store_true")
    args = ap.parse_args()
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    os.makedirs(OUT, exist_ok=True)
    epoch = int(os.environ.get("SOURCE_DATE_EPOCH", "1700000000"))
    t_start = time.time()

    if args.gen_stubs:
        open(STUBS, "w", encoding="utf-8", newline="\n").write(generate_stubs(parse_abi_def()[2]))
        print("regenerated", rel(STUBS))
        return 0

    gates = []

    def gate(gid, title, ok, detail, mandatory=True):
        gates.append({"id": gid, "title": title, "passed": bool(ok), "mandatory": mandatory, "detail": detail})
        print("  [%s] %-44s %s | %s" % (gid, title, "PASS" if ok else "FAIL", detail if isinstance(detail, str) else json.dumps(detail)[:300]))

    print("Salivo Stage 36.1 certification (SOURCE_DATE_EPOCH=%d)" % epoch)

    # ---- bootstrap: C0 -> C1 -> C2 -> C3 ---------------------------------------------------
    boot_log = ""
    if not args.skip_bootstrap or not (os.path.exists(C2) and os.path.exists(C3)):
        for f in os.listdir(os.path.join(ROOT, "target")):
            if f.startswith("stage3_") and f.endswith(".o"):
                os.remove(os.path.join(ROOT, "target", f))
        env = dict(os.environ, SOURCE_DATE_EPOCH=str(epoch), SALIVO_REPRODUCIBLE="1")
        code, boot_log = run([C0, "bootstrap", "--out-dir", BOOT], 1800, env=env)
        open(os.path.join(OUT, "bootstrap.log"), "w", encoding="utf-8").write(boot_log)
    have_c2 = os.path.exists(C2) and os.path.exists(C3)
    c2_sha = sha256_file(C2) if have_c2 else None
    c3_sha = sha256_file(C3) if have_c3_exists() else None
    # The runtime objects Stage 3 links are cached in target/; rebuild them from current sources.
    for f in os.listdir(os.path.join(ROOT, "target")):
        if f.startswith("stage3_") and f.endswith(".o"):
            os.remove(os.path.join(ROOT, "target", f))

    # ---- G1 inventory ---------------------------------------------------------------------
    missing = [f for f in REQUIRED_FILES if not os.path.exists(os.path.join(ROOT, f))]
    src_hash = hashlib.sha256()
    for f in sorted(set(REQUIRED_FILES) - set(missing) - {rel(STAGE_MANIFEST), rel(ABI_MANIFEST)}):
        src_hash.update(f.encode() + b"\0" + open(os.path.join(ROOT, f), "rb").read())
    source_fingerprint = src_hash.hexdigest().upper()
    gate("G1", "Runtime source inventory", not missing,
         "all %d required files present" % len(REQUIRED_FILES) if not missing else "missing: " + ", ".join(missing))

    # ---- G2 runtime builds ----------------------------------------------------------------
    code, text = run(["clang", "--target=" + TRIPLE, "-O2", "-Wall", "-Wextra", "-Werror", "-Wno-unused-parameter", "-c",
                      os.path.join(SRC, "salivo_aio_runtime.c"), "-o", os.path.join(OUT, "aio_check.o")], 300)
    code2, text2 = run(["clang", "-O2", "-w", "-c", os.path.join(SRC, "salivo_task_runtime.c"),
                        "-o", os.path.join(OUT, "task_check.o")], 300)
    gate("G2", "Runtime builds", code == 0 and code2 == 0 and have_c2,
         "salivo_aio_runtime.c (%s) builds with -Wall -Wextra -Werror; C2 = %s" % (TRIPLE, c2_sha) if code == 0 and have_c2
         else (text + text2)[-600:] or "C2 missing (bootstrap failed)")

    # ---- compile everything with C2 -------------------------------------------------------
    exe_dir = os.path.join(OUT, "bin")
    os.makedirs(exe_dir, exist_ok=True)
    builds = {}

    def c2_build(kind, name):
        src = os.path.join(ROOT, kind, "stage36_1", name + ".sal")
        out = os.path.join(exe_dir, name + EXE)
        ok, text = compile_c2(src, out) if have_c2 else (False, "no C2")
        builds[name] = {"source": rel(src), "compiler": "C2", "compiler_sha256": c2_sha, "built": ok,
                        "artifact_sha256": sha256_file(out) if ok else None}
        if not ok:
            builds[name]["error"] = text[-800:]
        return out if ok else None

    exes = {}
    for t in TESTS:
        exes[t] = c2_build("tests", t)
    for e in EXAMPLES:
        exes[e] = c2_build("examples", e)
    for b in BENCHMARKS:
        exes[b] = c2_build("benchmarks", b)

    results = {}

    def run_test(name, runs=1, timeout=300):
        rs = []
        for i in range(runs):
            if not exes.get(name):
                rs.append({"run": i, "exit": None, "passed": False, "output": "not built"})
                continue
            if name in NET_HEAVY:
                wait_for_ports()
            t0 = time.time()
            code, out = run([exes[name]], timeout)
            rs.append({"run": i, "exit": code, "seconds": round(time.time() - t0, 3), "passed": code == 0,
                       "markers": [l.strip() for l in out.splitlines() if l.startswith(("PASS", "IDLE", "tasks="))],
                       "failure": None if code == 0 else out[-1500:]})
        results[name] = rs
        return rs

    def markers(name):
        found = set()
        for r in results.get(name, []):
            if r["passed"]:
                found.update(r["markers"])
        return found

    def passed(name, *need):
        rs = results.get(name, [])
        ok = bool(rs) and all(r["passed"] for r in rs)
        have = markers(name)
        miss = [m for m in need if not any(h == m or h.startswith(m + " (") for h in have)]
        return ok and not miss, ("%d/%d runs passed" % (sum(r["passed"] for r in rs), len(rs))) + (("; missing " + ", ".join(miss)) if miss else "")

    for t in ["smoke", "runtime_core", "timers_channels", "net", "files", "negative", "idle",
              "async_await", "features", "raii"]:
        run_test(t)
    print("  running extreme x%d ..." % args.extreme_runs)
    run_test("extreme", runs=args.extreme_runs, timeout=600)
    print("  running stress x%d ..." % args.stress_runs)
    run_test("stress", runs=args.stress_runs, timeout=300)
    # race-sensitive suites are repeated too
    rc_extra = []
    for name in ["runtime_core", "timers_channels", "net"]:
        extra = []
        for i in range(3):
            if name in NET_HEAVY:
                wait_for_ports()
            code, out = run([exes[name]], 300) if exes.get(name) else (None, "not built")
            extra.append(code == 0)
        rc_extra.append((name, extra))
        if not all(extra):
            results[name].append({"run": "repeat", "exit": None, "passed": False, "markers": [], "failure": "repeat run failed"})

    ok, d = passed("runtime_core", "PASS parallel-workers", "PASS lifecycle-cycles")
    gate("G3", "Executor starts multiple workers", ok, d + "; worker counts 4/5/6 and 16 verified from live runtime state")
    ok, d = passed("runtime_core", "PASS parallel-workers")
    gate("G4", "Tasks execute concurrently", ok, d + "; 4 non-yielding tasks only finish when running simultaneously")
    ok, d = passed("runtime_core", "PASS spawn-1000", "PASS task-states", "PASS stale-handle")
    gate("G5", "Futures/await work", ok, d)
    ok, d = passed("net", "PASS tcp-100-clients-1000-requests", "PASS tcp-partial-transfer", "PASS tcp-disconnect",
                   "PASS tcp-errors", "PASS tcp-server-shutdown")
    gate("G6", "TCP async round trip", ok, d)
    ok, d = passed("net", "PASS udp-delivery", "PASS udp-boundaries", "PASS udp-concurrency", "PASS udp-errors")
    gate("G7", "UDP async round trip", ok, d)
    ok, d = passed("files", "PASS file-basics", "PASS file-concurrency", "PASS blocking-detector")
    gate("G8", "Async file I/O", ok, d)
    ok, d = passed("timers_channels", "PASS single-timer", "PASS timer-ordering", "PASS 10000-timers",
                   "PASS cancelled-timer", "PASS timeout", "PASS shutdown-with-timers")
    gate("G9", "Timers", ok, d)
    ok, d = passed("timers_channels", "PASS spsc", "PASS mpmc", "PASS close-while-waiting")
    gate("G10", "Channels", ok, d)
    ok, d = passed("timers_channels", "PASS backpressure")
    gate("G11", "Backpressure", ok, d)
    ok1, d1 = passed("timers_channels", "PASS cancelled-timer", "PASS cancel-while-waiting")
    ok2, d2 = passed("stress", "PASS cancel-race-timers", "PASS cancel-pending-io", "PASS cancel-file-io")
    gate("G12", "Cancellation", ok1 and ok2, "timers/channels " + d1 + "; stress " + d2)
    ok1, d1 = passed("runtime_core", "PASS lifecycle-cycles")
    ok2, d2 = passed("stress")
    ok3, d3 = passed("idle")
    idle_line = next((m for m in markers("idle") if m.startswith("IDLE workers")), "")
    gate("G13", "Graceful shutdown", ok1 and ok2 and ok3,
         "repeated create/start/run/shutdown/join/destroy " + d1 + "; shutdown with pending I/O, timers and channel waits " + d2 + "; " + idle_line)
    leak_free = all(r["passed"] for n in TESTS for r in results.get(n, []))
    gate("G14", "Ownership/leak checks", leak_free,
         "every program ends with runtimeDestroy, which fails if any runtime-owned object, fiber, timer or queued job remains; stress also checks buffers, sockets, files, threads")
    ok, d = passed("stress", "PASS mixed-workload")
    repeats = "; ".join("%s x3 %s" % (n, "ok" if all(x) else "FAILED") for n, x in rc_extra)
    gate("G15", "Stress suite", ok and all(all(x) for _, x in rc_extra), "stress " + d + "; " + repeats)

    ok, d = passed("async_await", "PASS async-await")
    gate("G22", "async func / await syntax", ok, d + "; both compilers desugar async/await to runtime tasks (int, bool, string parameters)")
    ok, d = passed("async_await", "PASS preemption")
    gate("G23", "Preemption at compiler-inserted safepoints", ok, d + "; a CPU-bound loop cannot starve a single worker past its time slice")
    ok, d = passed("raii", "PASS raii-resources", "PASS raii-scoped-tasks")
    gate("G24", "RAII owning guards (Drop)", ok, d + "; sockets, files, channels closed and scoped tasks cancelled at scope exit (Stage 3 compiler)")
    ok, d = passed("features", "PASS text-channels", "PASS ipv6-tcp", "PASS ipv6-udp", "PASS multi-runtime")
    gate("G25", "Multi-runtime, text channels, IPv6", ok, d)
    ok, d = passed("extreme", "PASS extreme-100k-tasks-20k-timers", "PASS extreme-1000-tcp-clients-20000-round-trips",
                   "PASS extreme-async-5000", "PASS extreme-channel-storm", "PASS extreme-lifecycle-churn")
    gate("G26", "Extreme stress suite", ok, d)

    # ---- G16 cross-generation / self-hosted compatibility -------------------------------------
    c0_dir = os.path.join(OUT, "c0")
    os.makedirs(c0_dir, exist_ok=True)
    c0_ok = []
    # raii needs a compiler that runs Drop at scope exit (Stage 3); the host pipeline does not
    for t in ["runtime_core", "timers_channels", "net", "files", "negative", "async_await", "features"]:
        shutil.copy(os.path.join(ROOT, "tests", "stage36_1", t + ".sal"), c0_dir)
        okb, exe, text = compile_c0(os.path.join(c0_dir, t + ".sal"), c0_dir) if os.path.exists(C0) else (False, "", "no C0")
        if t in NET_HEAVY:
            wait_for_ports()
        code, out = run([exe], 300) if okb else (None, text)
        c0_ok.append((t, okb and code == 0))
    converged = have_c2 and c2_sha == c3_sha
    gate("G16", "Cross-generation/self-hosted compatibility",
         converged and all(o for _, o in c0_ok) and all(b["built"] for b in builds.values()),
         "C2 = C3 = %s; every Stage 36.1 program built by C2 (no host fallback); host-built (C0) suite: %s" % (
             c2_sha, ", ".join("%s %s" % (t, "pass" if o else "FAIL") for t, o in c0_ok)))

    # ---- G19 negative tests (runtime + compile time) ------------------------------------------
    neg_ok, neg_d = passed("negative")
    compile_rejects = {}
    for name, expect in COMPILE_FAIL_TESTS.items():
        src = os.path.join(ROOT, "tests", "stage36_1", name + ".sal")
        ok_c2, text_c2 = compile_c2(src, os.path.join(exe_dir, name + EXE)) if have_c2 else (True, "")
        shutil.copy(src, c0_dir)
        ok_c0, _, text_c0 = compile_c0(os.path.join(c0_dir, name + ".sal"), c0_dir)
        compile_rejects[name] = {
            "C2_rejected": (not ok_c2) and any(e in text_c2 for e in expect),
            "C0_rejected": (not ok_c0) and any(e in text_c0 for e in expect),
        }
    rej_ok = all(v["C2_rejected"] and v["C0_rejected"] for v in compile_rejects.values())
    gate("G19", "Negative tests", neg_ok and rej_ok,
         "runtime misuse " + neg_d + "; awaiting a non-Task rejected at compile time by C2 (SEM022) and C0: " + str(rej_ok))

    # ---- G20 examples (built by C2, run as real programs) ----------------------------------
    ex_results = {}
    for e in ["file_copy", "timer_demo", "channel_pipeline", "cancellable_task", "timeout_operation"]:
        code, out = run([exes[e]], 120) if exes.get(e) else (None, "not built")
        ex_results[e] = code == 0
    for server, client in [("tcp_echo_server", "tcp_client"), ("udp_server", "udp_client")]:
        if exes.get(server) and exes.get(client):
            wait_for_ports()
            srv = subprocess.Popen([exes[server]], cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
            time.sleep(1.0)
            cl = [run([exes[client]], 30)[0] == 0 for _ in range(3)]
            try:
                srv_code = srv.wait(timeout=30)
            except subprocess.TimeoutExpired:
                srv.kill()
                srv_code = None
            ex_results[server] = srv_code == 0
            ex_results[client] = all(cl)
        else:
            ex_results[server] = ex_results[client] = False
    gate("G20", "End-to-end examples", all(ex_results.values()),
         ", ".join("%s %s" % (k, "ok" if v else "FAIL") for k, v in sorted(ex_results.items())))

    # ---- G17 ABI verification -------------------------------------------------------------
    layouts = {}
    probe = os.path.join(OUT, "abi_layout_probe.sal")
    open(probe, "w", encoding="utf-8").write(layout_probe_source())
    ok_probe, text = compile_c2(probe, os.path.join(exe_dir, "abi_layout_probe" + EXE)) if have_c2 else (False, "no C2")
    if ok_probe:
        code, out = run([os.path.join(exe_dir, "abi_layout_probe" + EXE)], 60)
        for line in out.splitlines():
            parts = line.split()
            if len(parts) == 4 and parts[0] == "LAYOUT":
                layouts[parts[1]] = {"size_bytes": int(parts[2]), "align_bytes": int(parts[3]),
                                     "source": "C2 size_of/align_of (Stage 35.4 semantic layout)"}
    expected_abi = build_abi_manifest(layouts)
    if args.write_manifests:
        open(ABI_MANIFEST, "w", encoding="utf-8", newline="\n").write(canonical_json(expected_abi))
        print("wrote", rel(ABI_MANIFEST))
    cons_ok, cons_problems = abi_consistency()
    committed = json.load(open(ABI_MANIFEST, encoding="utf-8")) if os.path.exists(ABI_MANIFEST) else {}
    man_ok, man_detail = verify_abi_manifest(committed, expected_abi)
    tampered = json.loads(json.dumps(committed))
    if tampered.get("functions"):
        tampered["functions"][0]["return"] = "string"
    tamper_detected = not verify_abi_manifest(tampered, expected_abi)[0]
    tampered2 = json.loads(json.dumps(committed))
    tampered2["runtime_abi_version"] = -1
    body2 = {k: v for k, v in tampered2.items() if k != "fingerprint_sha256"}
    tampered2["fingerprint_sha256"] = sha256_bytes(canonical_json(body2).encode("utf-8"))
    tamper2_detected = not verify_abi_manifest(tampered2, expected_abi)[0]
    gate("G17", "ABI verification",
         cons_ok and man_ok and tamper_detected and tamper2_detected and len(layouts) == len(LAYOUT_TYPES),
         "C definitions match %d ABI functions; %s; tamper (edited field) detected: %s; tamper (re-fingerprinted) detected: %s; layouts from C2: %d/%d%s" % (
             len(parse_abi_def()[2]), man_detail, tamper_detected, tamper2_detected, len(layouts), len(LAYOUT_TYPES),
             ("; problems: " + "; ".join(cons_problems)) if cons_problems else ""))

    # ---- benchmarks (C2-built, 3 runs each, median) ------------------------------------------
    bench = {}
    for b in BENCHMARKS:
        runs = []
        for _ in range(3):
            if b in NET_HEAVY:
                wait_for_ports()
            code, out = run([exes[b]], 300) if exes.get(b) else (None, "")
            rec = {}
            for line in out.splitlines():
                if line.startswith(("BENCH ", "RUNTIME ")):
                    for tok in line.split()[1:]:
                        k, _, v = tok.partition("=")
                        rec[k] = int(v) if v.lstrip("-").isdigit() else v
            rec["exit"] = code
            runs.append(rec)
        med = {}
        for k in runs[0]:
            vals = [r.get(k) for r in runs if isinstance(r.get(k), int)]
            med[k] = sorted(vals)[len(vals) // 2] if len(vals) == len(runs) else runs[0][k]
        if isinstance(med.get("worker_busy_us"), int) and isinstance(med.get("wall_us"), int) and med.get("workers"):
            med["worker_utilization_pct"] = round(100.0 * med["worker_busy_us"] / (med["workers"] * med["wall_us"]), 1)
        med["runs"] = len(runs)
        med["all_runs_ok"] = all(r["exit"] == 0 for r in runs)
        bench[b] = med
    gate("G21", "Benchmarks run and are recorded", all(v["all_runs_ok"] for v in bench.values()),
         "; ".join("%s ok" % k if v["all_runs_ok"] else "%s FAILED" % k for k, v in bench.items()))

    # ---- G18 release bundle ---------------------------------------------------------------
    test_metadata = {
        "compiler_generation": "C2", "compiler_sha256": c2_sha,
        "programs": {k: {"source": v["source"], "built": v["built"], "artifact_sha256": v["artifact_sha256"]} for k, v in sorted(builds.items())},
        "tests": {k: all(r["passed"] for r in v) for k, v in sorted(results.items())},
    }
    open(os.path.join(OUT, "test_metadata.json"), "w", encoding="utf-8", newline="\n").write(canonical_json(test_metadata))
    stage_manifest = build_stage_manifest(expected_abi)
    # the compiler hash is target-specific: it is recorded in the report, not the committed manifest
    if args.write_manifests:
        open(STAGE_MANIFEST, "w", encoding="utf-8", newline="\n").write(canonical_json(stage_manifest))
        print("wrote", rel(STAGE_MANIFEST))
    stage_man_committed_ok = os.path.exists(STAGE_MANIFEST) and \
        open(STAGE_MANIFEST, encoding="utf-8").read() == canonical_json(stage_manifest)
    members = bundle_members(C2 if have_c2 else STAGE_MANIFEST)
    b1 = os.path.join(OUT, "salivo_stage36_1_release.tar.gz")
    b2 = os.path.join(OUT, "salivo_stage36_1_release.rebuild.tar.gz")
    h1 = build_bundle(b1, members, epoch)
    h2 = build_bundle(b2, members, epoch)
    os.remove(b2)
    bundle_ok, bundle_problems = verify_bundle(b1, members, c2_sha)
    gate("G18", "Release artifact verification", have_c2 and bundle_ok and h1 == h2 and stage_man_committed_ok,
         "bundle %s (%d members) re-read: members, hashes, stage manifest, ABI fingerprint and bundled C2 verified; rebuilt bundle identical: %s%s%s" % (
             h1, len(members), h1 == h2,
             "" if stage_man_committed_ok else "; committed STAGE_36_1_MANIFEST.json does not match the certified sources/compiler (rerun with --write-manifests after an intended change)",
             ("; problems: " + "; ".join(bundle_problems)) if bundle_problems else ""))

    # ---- report ---------------------------------------------------------------------------
    order = ["G%d" % i for i in range(1, 27)]
    gates.sort(key=lambda g: order.index(g["id"]))
    failed = [g["id"] for g in gates if g["mandatory"] and not g["passed"]]
    verdict = "🟢 VERIFIED COMPLETE" if not failed else "🔴 STAGE 36.1 NOT COMPLETE"
    report = {
        "stage": "36.1",
        "title": "Multi-threaded Async I/O Runtime",
        "implementation_version": IMPLEMENTATION_VERSION,
        "compiler_generation_used": "C2",
        "compiler_sha256": {"C2": c2_sha, "C3": c3_sha, "converged": c2_sha == c3_sha},
        "runtime_abi_version": expected_abi["runtime_abi_version"],
        "runtime_abi_fingerprint": expected_abi["fingerprint_sha256"],
        "source_fingerprint": source_fingerprint,
        "source_date_epoch": epoch,
        "builds": builds,
        "test_results": {k: [{kk: vv for kk, vv in r.items() if kk != "failure" or vv} for r in v] for k, v in results.items()},
        "compile_time_rejections": compile_rejects,
        "stress_results": {"stress_runs": len(results.get("stress", [])),
                           "stress_passed": sum(r["passed"] for r in results.get("stress", [])),
                           "repeated_suites": {n: x for n, x in rc_extra}},
        "examples": ex_results,
        "benchmark_results": bench,
        "platform_matrix": {
            "x86_64-pc-windows-msvc": "IOCP reactor + fibers",
            "x86_64-unknown-linux-gnu": "epoll reactor (poll with SALIVO_AIO_POLL=1) + ucontext fibers",
            "arm64-apple-darwin": "poll reactor + ucontext fibers",
            "certified_on_this_run": TRIPLE,
        },
        "release_artifacts": {rel(b1): h1, "compiler/salivoc_gen2.exe": c2_sha,
                              rel(ABI_MANIFEST): sha256_file(ABI_MANIFEST), rel(STAGE_MANIFEST): sha256_file(STAGE_MANIFEST)},
        "known_limitations": [
            "Each platform is certified by running this script on it; the report records which target ran (certified_on_this_run).",
            "async func parameters are int, bool or string, and the result is int; awaiting yields Result<int, AioError>.",
            "Automatic close through Drop guards needs a compiler that runs Drop at scope exit: the Stage 3 compiler (sf's default code generator) does, the host Rust pipeline does not (resources are then reclaimed by runtimeDestroy).",
            "Preemption happens at safepoints the compiler inserts at loop back-edges in files that import salivo.std.runtime; a long-running C call cannot be preempted (the blocking detector reports it).",
            "Up to 32 live runtimes per process; threads outside a worker pick one with runtimeUse.",
            "Channels carry int or string values; a file handle serves one positional user at a time (a concurrent read/write/seek fails InvalidArgument).",
            "On POSIX, regular-file reads and writes run on the blocking pool (regular files are not pollable); on Windows they are overlapped IOCP operations.",
            "Tasks run on 256 KiB-reserve fiber stacks (SALIVO_AIO_STACK_KB); deep recursion inside a task can overflow it.",
        ],
        "gates": gates,
        "failed_mandatory_gates": failed,
        "final_verdict": verdict,
        "elapsed_seconds": round(time.time() - t_start, 1),
    }
    open(REPORT, "w", encoding="utf-8", newline="\n").write(canonical_json(report))
    print("=" * 79)
    print("FINAL VERDICT: %s (%d/%d mandatory gates passed)" % (verdict, sum(g["passed"] for g in gates if g["mandatory"]),
                                                              sum(1 for g in gates if g["mandatory"])))
    print("report:", rel(REPORT))
    return 0 if not failed else 1


def have_c3_exists():
    return os.path.exists(C3)


if __name__ == "__main__":
    sys.exit(main())
