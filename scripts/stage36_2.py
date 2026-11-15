#!/usr/bin/env python3
# SPDX-License-Identifier: FSL-1.1-Apache-2.0
"""Salivo Stage 36.2 certification driver - zero-copy HTTP/1.1 + HTTP/2 transport.

Builds (or reuses) the self-hosted chain C0 -> C1 -> C2 -> C3, compiles every Stage 36.2 test,
example and benchmark with C2 only (no fallback), runs them (stress repeatedly), compares one
program across C0/C1/C2/C3, verifies the HTTP ABI against the canonical definition, builds the
release bundle twice (must be byte-identical), re-opens and verifies it, and writes
STAGE_36_2_VERIFICATION_REPORT.json. The verdict is derived only from the gates.

usage:
  python scripts/stage36_2.py                  full certification
  python scripts/stage36_2.py --skip-bootstrap reuse target/bootstrap_s362 (C1/C2/C3 must exist)
  python scripts/stage36_2.py --stress-runs N  repetitions of the stress suite (default 5)
  python scripts/stage36_2.py --write-manifests  regenerate STAGE_36_2_ABI_MANIFEST.json and
                                                 STAGE_36_2_MANIFEST.json after an intended change
Exit status 0 only when every mandatory gate passed.
"""
import argparse
import json
import os
import re
import shutil
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import stage36_1 as s1  # shared helpers: ABI parsing, canonical JSON, bundles, compiler runs

ROOT, SRC, EXE, TRIPLE = s1.ROOT, s1.SRC, s1.EXE, s1.TRIPLE
BOOT = os.path.join(ROOT, "target", "bootstrap_s362")
OUT = os.path.join(ROOT, "target", "stage36_2")
C0 = s1.C0
C1, C2, C3 = (os.path.join(BOOT, "salivoc_gen%d%s" % (g, EXE)) for g in (1, 2, 3))
ABI_MANIFEST = os.path.join(ROOT, "STAGE_36_2_ABI_MANIFEST.json")
STAGE_MANIFEST = os.path.join(ROOT, "STAGE_36_2_MANIFEST.json")
REPORT = os.path.join(ROOT, "STAGE_36_2_VERIFICATION_REPORT.json")
IMPLEMENTATION_VERSION = "36.2.0"
PREFIX = "salivo-stage36.2/"

HTTP_SOURCES = [
    "crates/salivo_backend/src/salivo_aio_http.inc",
    "crates/salivo_backend/src/salivo_aio_abi.def",
    "crates/salivo_backend/src/salivo_aio_runtime.c",
    "crates/salivo_backend/src/salivo_aio_unsupported.inc",
    "std/http.sal",
    "std/runtime.sal",
]
TESTS = ["http1", "http2", "http1_negative", "http2_negative", "lifecycle", "stress"]
EXAMPLES = ["http_server", "streaming_upload", "http2_multiplex"]
BENCHMARKS = ["bench_http"]
DOC = "docs/STAGE_36_2_HTTP.md"
REQUIRED = HTTP_SOURCES + [DOC, "scripts/stage36_2.py", s1.rel(ABI_MANIFEST), s1.rel(STAGE_MANIFEST)] \
    + ["tests/stage36_2/%s.sal" % t for t in TESTS] + ["examples/stage36_2/%s.sal" % e for e in EXAMPLES] \
    + ["benchmarks/stage36_2/%s.sal" % b for b in BENCHMARKS] + ["tests/stage36_2/native_smoke.c"]


def compile_with(compiler, src, out):
    """Stage 3 compilers C1/C2/C3 share one invocation contract; the generation is explicit."""
    saved = s1.C2
    s1.C2 = compiler
    try:
        return s1.compile_c2(src, out)
    finally:
        s1.C2 = saved


def http_abi():
    version, errors, fns = s1.parse_abi_def()
    http = [f for f in fns if f["intrinsic"].startswith("rtaiohttp")]
    http_errors = {k: v for k, v in errors.items() if v <= -18}
    body = {
        "manifest": "Salivo Stage 36.2 HTTP transport ABI",
        "runtime_abi_version": version,
        "source": "crates/salivo_backend/src/salivo_aio_abi.def (rtaiohttp* rows)",
        "runtime_abi_fingerprint": s1.sha256_bytes(s1.canonical_json({"v": version, "e": errors, "f": fns}).encode()),
        "error_codes": http_errors,
        "functions": http,
        "value_model": "every parameter/result is an i64 or a NUL-terminated UTF-8 pointer; connections and "
                       "exchanges are generation-checked runtime handles; *_str results are new heap strings owned by the caller",
        "platforms": {
            "x86_64-pc-windows-msvc": "implemented on the 36.1 IOCP transport; certified by this script on Windows",
            "x86_64-unknown-linux-gnu": "implemented on the 36.1 epoll transport (no platform code in the HTTP layer); certified by running this script on Linux",
            "arm64-apple-darwin": "implemented on the 36.1 poll(2) transport; certified by running this script on macOS",
        },
    }
    body["fingerprint_sha256"] = s1.sha256_bytes(s1.canonical_json(body).encode("utf-8"))
    return body


def stage_manifest(abi):
    files = {f: s1.sha256_file(os.path.join(ROOT, f)) for f in sorted(set(REQUIRED) - {s1.rel(ABI_MANIFEST), s1.rel(STAGE_MANIFEST)})}
    return {
        "stage": "36.2",
        "title": "Zero-Copy HTTP/1.1 + HTTP/2",
        "implementation_version": IMPLEMENTATION_VERSION,
        "runtime_abi_version": abi["runtime_abi_version"],
        "http_abi_fingerprint": abi["fingerprint_sha256"],
        "public_module": "salivo.std.http",
        "certification_compiler": "C2 (compiler/stage3 built by C1)",
        "files": files,
    }


def bundle_members(c2_exe, meta):
    members = [("compiler/salivoc_gen2" + EXE, c2_exe), ("verification/test_metadata.json", meta)]
    for f in sorted(set(REQUIRED)):
        members.append((f, os.path.join(ROOT, f)))
    return sorted(members)


def build_bundle(path, members, epoch):
    import gzip, io, tarfile
    raw = io.BytesIO()
    with tarfile.open(fileobj=raw, mode="w", format=tarfile.PAX_FORMAT) as tar:
        for name, src in members:
            data = open(src, "rb").read()
            info = tarfile.TarInfo(PREFIX + name)
            info.size, info.mtime = len(data), epoch
            info.mode = 0o755 if name.endswith(".exe") else 0o644
            info.uid = info.gid = 0
            info.uname = info.gname = ""
            tar.addfile(info, io.BytesIO(data))
    with open(path, "wb") as f:
        with gzip.GzipFile(filename="", mode="wb", fileobj=f, mtime=epoch) as gz:
            gz.write(raw.getvalue())
    return s1.sha256_file(path)


def verify_bundle(path, members, c2_sha, abi):
    import tarfile
    problems = []
    expected = {PREFIX + n: s1.sha256_file(src) for n, src in members}
    got = {}
    with tarfile.open(path, "r:gz") as tar:
        for m in tar.getmembers():
            got[m.name] = s1.sha256_bytes(tar.extractfile(m).read())
        man = json.loads(tar.extractfile(PREFIX + s1.rel(STAGE_MANIFEST).replace(os.sep, "/")).read())
        bundled_abi = json.loads(tar.extractfile(PREFIX + s1.rel(ABI_MANIFEST).replace(os.sep, "/")).read())
    if set(got) != set(expected):
        problems.append("member set differs")
    problems += ["hash mismatch: " + n for n in sorted(set(got) & set(expected)) if got[n] != expected[n]]
    if got.get(PREFIX + "compiler/salivoc_gen2" + EXE) != c2_sha:
        problems.append("bundled compiler is not the certifying C2")
    for f, h in man["files"].items():
        if got.get(PREFIX + f) != h:
            problems.append("stage manifest disagrees with bundled " + f)
    if man["http_abi_fingerprint"] != bundled_abi.get("fingerprint_sha256") or bundled_abi != abi:
        problems.append("bundled ABI manifest does not match the canonical ABI")
    return not problems, problems


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--skip-bootstrap", action="store_true")
    ap.add_argument("--stress-runs", type=int, default=5)
    ap.add_argument("--write-manifests", action="store_true")
    args = ap.parse_args()
    if args.write_manifests and args.skip_bootstrap:
        # Recorded evidence must bind current source -> C1 -> C2, never a pre-existing C2
        ap.error("--write-manifests cannot be combined with --skip-bootstrap")
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    os.makedirs(OUT, exist_ok=True)
    epoch = int(os.environ.get("SOURCE_DATE_EPOCH", "1700000000"))
    t_start = time.time()

    abi = http_abi()
    if args.write_manifests:
        open(ABI_MANIFEST, "w", encoding="utf-8", newline="\n").write(json.dumps(abi, indent=2, sort_keys=True) + "\n")
        open(STAGE_MANIFEST, "w", encoding="utf-8", newline="\n").write(json.dumps(stage_manifest(abi), indent=2, sort_keys=True) + "\n")
        print("wrote", s1.rel(ABI_MANIFEST), "and", s1.rel(STAGE_MANIFEST))
        return 0

    gates = []

    def gate(gid, title, ok, detail):
        gates.append({"id": gid, "title": title, "passed": bool(ok), "mandatory": True, "detail": detail})
        print("  [%s] %-40s %s | %s" % (gid, title, "PASS" if ok else "FAIL", str(detail)[:240]))

    print("Salivo Stage 36.2 certification (SOURCE_DATE_EPOCH=%d)" % epoch)

    # ---- bootstrap: C0 -> C1 -> C2 -> C3 (C2 = C3 required) ------------------------------------
    if not args.skip_bootstrap or not all(os.path.exists(p) for p in (C1, C2, C3)):
        env = dict(os.environ, SOURCE_DATE_EPOCH=str(epoch), SALIVO_REPRODUCIBLE="1")
        code, log = s1.run([C0, "bootstrap", "--out-dir", BOOT], 1800, env=env)
        open(os.path.join(OUT, "bootstrap.log"), "w", encoding="utf-8").write(log)
    have = all(os.path.exists(p) for p in (C1, C2, C3))
    c2_sha = s1.sha256_file(C2) if have else None
    for f in os.listdir(os.path.join(ROOT, "target")):  # runtime objects are rebuilt from current sources
        if f.startswith("stage3_") and f.endswith(".o"):
            os.remove(os.path.join(ROOT, "target", f))

    # ---- G1 inventory -------------------------------------------------------------------------
    missing = [f for f in REQUIRED if not os.path.exists(os.path.join(ROOT, f))]
    gate("G1", "HTTP source inventory", not missing, "%d files present" % len(REQUIRED) if not missing else "missing " + ", ".join(missing))

    # ---- G2 ABI validation --------------------------------------------------------------------
    ok_abi, problems = s1.abi_consistency()
    used = set(re.findall(r"\b(rtaio\w+)\s*\(", open(os.path.join(ROOT, "std", "http.sal"), encoding="utf-8").read()))
    declared = {f["intrinsic"] for f in s1.parse_abi_def()[2]}
    problems += ["std/http.sal calls undeclared " + u for u in sorted(used - declared)]
    runtime_c = open(os.path.join(SRC, "salivo_aio_runtime.c"), encoding="utf-8").read()
    if "#define SA_ABI_VERSION %d" % abi["runtime_abi_version"] not in runtime_c:
        problems.append("SA_ABI_VERSION differs from @abi_version")
    code, text = s1.run(["clang", "--target=" + TRIPLE, "-O2", "-Wall", "-Wextra", "-Werror", "-Wno-unused-parameter", "-c",
                         os.path.join(SRC, "salivo_aio_runtime.c"), "-o", os.path.join(OUT, "aio_check.o")], 300)
    if code != 0:
        problems.append("runtime does not build with -Wall -Wextra -Werror: " + text[-300:])
    gate("G2", "HTTP ABI validation", ok_abi and not problems,
         "%d HTTP functions, %d HTTP error codes; C defs, stubs and std/http.sal agree with the .def" % (len(abi["functions"]), len(abi["error_codes"]))
         if ok_abi and not problems else "; ".join(problems)[:600])

    # ---- compile everything with C2 (no fallback) ------------------------------------------------
    exe_dir = os.path.join(OUT, "bin")
    os.makedirs(exe_dir, exist_ok=True)
    builds, exes = {}, {}
    for kind, names in (("tests", TESTS), ("examples", EXAMPLES), ("benchmarks", BENCHMARKS)):
        for n in names:
            src = os.path.join(ROOT, kind, "stage36_2", n + ".sal")
            out = os.path.join(exe_dir, n + EXE)
            ok, text = compile_with(C2, src, out) if have else (False, "no C2")
            builds[n] = {"source": s1.rel(src), "compiler": "C2", "compiler_sha256": c2_sha, "built": ok,
                         "artifact_sha256": s1.sha256_file(out) if ok else None}
            if not ok:
                builds[n]["error"] = text[-600:]
            exes[n] = out if ok else None

    outputs, results = {}, {}

    def run_prog(name, runs=1, timeout=300):
        rs = []
        for i in range(runs):
            s1.wait_for_ports()
            if not exes.get(name):
                rs.append({"run": i, "passed": False, "failure": "not built"})
                continue
            t0 = time.time()
            code, out = s1.run([exes[name]], timeout)
            rs.append({"run": i, "exit": code, "seconds": round(time.time() - t0, 2), "passed": code == 0,
                       "failure": None if code == 0 else out[-1200:]})
            outputs.setdefault(name, []).append(out)
        results[name] = rs
        return rs

    for t in ["http1", "http2", "http1_negative", "http2_negative", "lifecycle"]:
        print("  running", t)
        run_prog(t)
    print("  running stress x%d" % args.stress_runs)
    run_prog("stress", runs=args.stress_runs)
    for e in EXAMPLES:
        run_prog(e)
    print("  running benchmarks")
    run_prog("bench_http", timeout=600)

    def ok_with(name, *lines):
        rs = results.get(name, [])
        good = bool(rs) and all(r["passed"] for r in rs)
        text = "\n".join(outputs.get(name, []))
        miss = [l for l in lines if l not in text]
        return good and not miss, "%d/%d runs passed%s" % (sum(r["passed"] for r in rs), len(rs), ("; missing " + ", ".join(miss)) if miss else "")

    def grab(name, pattern):
        m = re.search(pattern, "\n".join(outputs.get(name, [])))
        return m.groups() if m else None

    def gate_all(gid, title, *checks):
        oks, details = zip(*checks)
        gate(gid, title, all(oks), " | ".join(details))

    gate_all("G3", "HTTP/1.1 parser", ok_with("http1", "A basic GET ok", "B fragmented delivery ok", "target forms ok"),
             ok_with("http1_negative", "malformed / smuggling cases ok"))
    gate_all("G4", "HTTP/1.1 serializer", ok_with("http1", "A basic GET ok", "typed API + automatic Host ok", "streamed response ok", "pipelining ok"),
             ok_with("http_server", "http_server example ok"))
    gate_all("G5", "HTTP/1.1 keep-alive", ok_with("http1", "C keep-alive ok", "E concurrent clients ok"))
    gate_all("G6", "Streaming request body", ok_with("http1", "B streaming POST ok"),
             ok_with("streaming_upload", "streaming_upload example ok"))
    gate_all("G7", "Streaming response body", ok_with("http1", "streamed response ok"),
             ok_with("lifecycle", "HTTP/1.1 backpressure ok", "HTTP/2 backpressure ok"))
    gate_all("G8", "Chunked encoding", ok_with("http1", "D chunked ok"), ok_with("http1_negative", "HTTP1 NEGATIVE OK"))

    zc = grab("http1", r"views=(\d+) copies=(\d+) segment_allocs=(\d+)")
    up = grab("streaming_upload", r"zero-copy body bytes: (\d+)\s+copied body bytes:\s+(\d+)\s+new receive buffers:\s+(\d+)")
    zc_ok = bool(zc and up) and int(zc[0]) >= 8 << 20 and int(zc[1]) < 1024 and int(zc[2]) < 64 \
        and int(up[0]) == 32 << 20 and int(up[1]) < 1024 and int(up[2]) < 16
    gate("G9", "Zero-copy receive path", zc_ok,
         "8 MiB POST: %s view bytes, %s copied, %s new segments; 32 MiB upload: %s view bytes, %s copied, %s new segments"
         % (zc + up if zc and up else ("?",) * 6))
    large = grab("bench_http", r"name=h1_large_get requests=(\d+).*?copied_bytes_per_req=(\d+)")
    gate("G10", "Zero-copy response path", bool(large) and int(large[1]) < 4096,
         "1 MiB responses: %s copied bytes per response (bodies above 4 KiB are written from the caller's buffer)" % (large[1] if large else "?"))
    gate_all("G11", "HTTP/2 frame parser", ok_with("http2", "HTTP2 OK"), ok_with("http2_negative", "HTTP/2 negative cases ok"))
    gate_all("G12", "HTTP/2 frame serializer", ok_with("http2", "F handshake ok", "HPACK RFC 7541 vectors ok"),
             ok_with("http2_multiplex", "http2_multiplex example ok"))
    gate_all("G13", "HTTP/2 multiplexing", ok_with("http2", "G multiplexing ok"), ok_with("stress", "500 HTTP/2 streams ok"))
    gate_all("G14", "HTTP/2 flow control", ok_with("http2", "H flow control ok"), ok_with("lifecycle", "HTTP/2 backpressure ok"))
    gate_all("G15", "HTTP/2 SETTINGS", ok_with("http2", "F handshake ok"), ok_with("http2_negative", "HTTP2 NEGATIVE OK"))
    gate_all("G16", "HTTP/2 RST_STREAM", ok_with("http2", "I RST_STREAM ok"), ok_with("stress", "stream cancellation races ok"))
    gate_all("G17", "HTTP/2 GOAWAY", ok_with("http2", "J GOAWAY ok"))
    gate_all("G18", "HPACK", ok_with("http2", "HPACK RFC 7541 vectors ok"), ok_with("http2_negative", "HTTP2 NEGATIVE OK"))
    gate_all("G19", "Cancellation", ok_with("lifecycle", "cancellation ok"), ok_with("stress", "connection shutdown during active requests ok"))
    gate_all("G20", "Timeouts", ok_with("http1_negative", "slowloris ok", "idle timeout ok", "read timeout ok"),
             ok_with("lifecycle", "write timeout ok", "stream timeout ok"), ok_with("stress", "request timeout races ok"))
    gate_all("G21", "Backpressure", ok_with("lifecycle", "HTTP/1.1 backpressure ok", "HTTP/2 backpressure ok"))
    gate_all("G22", "Memory/leak tests", ok_with("lifecycle", "leak cycles ok", "LIFECYCLE OK"),
             *[ok_with(t, "OK") for t in ["http1", "http2", "http1_negative", "http2_negative"]])
    gate_all("G23", "Protocol negative tests", ok_with("http1_negative", "HTTP1 NEGATIVE OK"), ok_with("http2_negative", "HTTP2 NEGATIVE OK"))
    gate_all("G24", "Concurrency stress", ok_with("stress", "1000 HTTP/1.1 requests / 100 clients ok", "STRESS OK"))

    all_built = have and all(b["built"] for b in builds.values())
    gate("G25", "C2 self-hosted compilation", all_built,
         "%d programs compiled by C2 %s (no fallback)" % (len(builds), c2_sha) if all_built
         else "not built: " + ", ".join(n for n, b in builds.items() if not b["built"]))

    # ---- G26 ABI fingerprint: committed manifest == regenerated; tampering is detected ---------------
    committed = json.load(open(ABI_MANIFEST, encoding="utf-8")) if os.path.exists(ABI_MANIFEST) else {}
    ok_m, d_m = s1.verify_abi_manifest(committed, abi)
    tampered = json.loads(json.dumps(abi))
    tampered["functions"][0]["ownership"] += " (tampered)"
    ok_t, _ = s1.verify_abi_manifest(tampered, abi)
    stage = json.load(open(STAGE_MANIFEST, encoding="utf-8")) if os.path.exists(STAGE_MANIFEST) else {}
    stale = [f for f, h in stage.get("files", {}).items() if s1.sha256_file(os.path.join(ROOT, f)) != h]
    ok26 = ok_m and not ok_t and stage.get("http_abi_fingerprint") == abi["fingerprint_sha256"] and not stale
    gate("G26", "ABI/fingerprint verification", ok26,
         "fingerprint %s; tamper detected; stage manifest current" % abi["fingerprint_sha256"][:16] if ok26
         else "%s; tamper detected=%s; stale=%s" % (d_m, not ok_t, stale[:5]))

    # ---- differential C0/C1/C2/C3 on a representative HTTP program ------------------------------------
    diff = {}
    prog = os.path.join(ROOT, "examples", "stage36_2", "http_server.sal")
    for gen, comp in (("C1", C1), ("C2", C2), ("C3", C3)):
        out = os.path.join(exe_dir, "diff_%s%s" % (gen, EXE))
        ok, _ = compile_with(comp, prog, out) if os.path.exists(comp) else (False, "")
        code, text = s1.run([out], 120) if ok else (None, "")
        diff[gen] = {"built": ok, "exit": code, "stdout_sha256": s1.sha256_bytes(text.encode())}
    c0dir = os.path.join(OUT, "c0")
    os.makedirs(c0dir, exist_ok=True)
    shutil.copy(prog, c0dir)
    env0 = dict(os.environ, SALIVO_COMPILER="rust")
    code, text = s1.run([C0, "build", "http_server.sal"], 600, env=env0, cwd=c0dir)
    exe0 = os.path.join(c0dir, "build", "http_server" + EXE)
    code0, out0 = s1.run([exe0], 120) if os.path.exists(exe0) else (None, text[-300:])
    diff["C0"] = {"built": os.path.exists(exe0), "exit": code0, "stdout_sha256": s1.sha256_bytes(out0.encode())}
    same = len({(d["exit"], d["stdout_sha256"]) for d in diff.values()}) == 1 and all(d["built"] for d in diff.values())
    c2c3 = diff["C2"] == diff["C3"] and have and s1.sha256_file(C2) == s1.sha256_file(C3)

    # ---- G27 release bundle ----------------------------------------------------------------------
    meta = os.path.join(OUT, "test_metadata.json")
    json.dump({"builds": builds, "results": results, "differential": diff}, open(meta, "w", encoding="utf-8"), indent=1, sort_keys=True)
    ok27, d27 = False, "C2 or a required file is missing"
    if have and not missing:
        members = bundle_members(C2, meta)
        a = build_bundle(os.path.join(OUT, "salivo-stage36.2-a.tar.gz"), members, epoch)
        b = build_bundle(os.path.join(OUT, "salivo-stage36.2.tar.gz"), members, epoch)
        ok_v, probs = verify_bundle(os.path.join(OUT, "salivo-stage36.2.tar.gz"), members, c2_sha, abi)
        ok27 = a == b and ok_v
        d27 = "%d members, reproducible sha256 %s, re-read and verified" % (len(members), b[:16]) if ok27 \
            else "reproducible=%s; %s" % (a == b, "; ".join(probs)[:400])
    gate("G27", "Release artifact verification", ok27, d27)

    # ---- G28 native ABI smoke: the transport driven from C on this host, and on Linux via Docker ----
    smoke_src = os.path.join(ROOT, "tests", "stage36_2", "native_smoke.c")
    smoke_exe = os.path.join(exe_dir, "native_smoke" + EXE)
    libs = ["-lws2_32", "-luser32", "-ladvapi32"] if s1.IS_WIN else ["-pthread"]
    code, text = s1.run(["clang", "-O2", "-w", smoke_src, "-o", smoke_exe] + libs, 300)
    runs = [s1.run([smoke_exe], 120) for _ in range(3)] if code == 0 else []
    ok28 = code == 0 and all(c == 0 and "NATIVE SMOKE OK" in o for c, o in runs)
    linux = "not run (docker unavailable)"
    if s1.IS_WIN and shutil.which("docker"):
        dc, dout = s1.run(["docker", "run", "--rm", "-v", ROOT.replace("\\", "/") + ":/s", "-w", "/s", "gcc:14", "sh", "-c",
                           "gcc -O2 -Wall -Wextra -Werror -Wno-unused-parameter -std=gnu11 -c crates/salivo_backend/src/salivo_aio_runtime.c -o /tmp/a.o"
                           " && gcc -O2 -w -pthread tests/stage36_2/native_smoke.c -o /tmp/smoke"
                           " && for i in 1 2 3; do /tmp/smoke || exit 1; done && SALIVO_AIO_POLL=1 /tmp/smoke"], 900,
                          env=dict(os.environ, MSYS_NO_PATHCONV="1"))
        linux = "passed (gcc -Werror build, epoll x3, poll x1)" if dc == 0 and dout.count("NATIVE SMOKE OK") == 4 else "FAILED: " + dout[-300:]
    gate("G28", "Native ABI smoke (C harness)", ok28,
         "host: %d/3 runs passed; linux-x86_64 docker: %s" % (sum(c == 0 for c, _ in runs), linux) if code == 0 else text[-300:])

    bench = {}
    for line in "\n".join(outputs.get("bench_http", [])).splitlines():
        if line.startswith("BENCH name="):
            kv = dict(p.split("=", 1) for p in line[6:].split())
            bench[kv.pop("name")] = {k: int(v) if v.lstrip("-").isdigit() else v for k, v in kv.items()}

    verdict = all(g["passed"] for g in gates) and same and c2c3
    report = {
        "stage": "36.2", "title": "Zero-Copy HTTP/1.1 + HTTP/2", "implementation_version": IMPLEMENTATION_VERSION,
        "platform": TRIPLE, "source_date_epoch": epoch,
        "compilers": {"C2_sha256": c2_sha, "C3_sha256": s1.sha256_file(C3) if os.path.exists(C3) else None, "C2_equals_C3": c2c3},
        "http_abi_fingerprint": abi["fingerprint_sha256"], "runtime_abi_version": abi["runtime_abi_version"],
        "differential_C0_C1_C2_C3": {"program": "examples/stage36_2/http_server.sal", "identical": same, "results": diff},
        "gates": gates, "benchmarks": bench,
        "tests": {n: [{k: v for k, v in r.items() if k != "failure" or v} for r in rs] for n, rs in results.items()},
        "verdict": "VERIFIED COMPLETE" if verdict else "NOT CERTIFIED",
        "seconds": round(time.time() - t_start, 1),
    }
    open(REPORT, "w", encoding="utf-8", newline="\n").write(json.dumps(report, indent=2, sort_keys=True) + "\n")
    print("  differential C0/C1/C2/C3 identical: %s; C2 == C3: %s" % (same, c2c3))
    print("VERDICT:", report["verdict"], "(%d/%d gates)" % (sum(g["passed"] for g in gates), len(gates)))
    return 0 if verdict else 1


if __name__ == "__main__":
    sys.exit(main())
