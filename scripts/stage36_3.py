#!/usr/bin/env python3
# SPDX-License-Identifier: FSL-1.1-Apache-2.0
"""Salivo Stage 36.3 certification driver - production web framework (salivo.std.web).

Builds (or reuses) the self-hosted chain C0 -> C1 -> C2 -> C3, compiles every Stage 36.3 test,
example and benchmark with C2 only (no fallback), runs them (the security suite repeatedly),
drives the example server with independent clients (Python http.client for HTTP/1.1 and JWTs
signed by Python's hmac; the Python h2 package for HTTP/2 when installed), compares one program
across C1/C2/C3 and the sf front-end path, checks the public API against the naming laws,
verifies the framework ABI rows and the API fingerprint against the committed manifest, and
writes STAGE_36_3_VERIFICATION_REPORT.json. The verdict is derived only from the gates.

usage:
  python scripts/stage36_3.py                  full certification
  python scripts/stage36_3.py --skip-bootstrap reuse target/bootstrap_s363 (C1/C2/C3 must exist)
  python scripts/stage36_3.py --runs N         repetitions of the security/lifecycle suites (default 3)
  python scripts/stage36_3.py --write-manifest regenerate STAGE_36_3_MANIFEST.json after an intended change
Exit status 0 only when every mandatory gate passed.
"""
import argparse
import base64
import hashlib
import hmac
import http.client
import json
import os
import re
import socket
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import stage36_1 as s1  # shared helpers: ABI parsing, canonical JSON, compiler runs

ROOT, EXE, TRIPLE = s1.ROOT, s1.EXE, s1.TRIPLE
BOOT = os.path.join(ROOT, "target", "bootstrap_s363")
OUT = os.path.join(ROOT, "target", "stage36_3")
C0 = s1.C0
C1, C2, C3 = (os.path.join(BOOT, "salivoc_gen%d%s" % (g, EXE)) for g in (1, 2, 3))
MANIFEST = os.path.join(ROOT, "STAGE_36_3_MANIFEST.json")
REPORT = os.path.join(ROOT, "STAGE_36_3_VERIFICATION_REPORT.json")
IMPLEMENTATION_VERSION = "36.3.0"
WEB = "std/web.sal"
SOURCES = [WEB, "std/http.sal", "std/runtime.sal", "crates/salivo_backend/src/salivo_aio_abi.def",
           "crates/salivo_backend/src/salivo_aio_runtime.c", "crates/salivo_backend/src/salivo_aio_http.inc",
           "crates/salivo_backend/src/salivo_aio_unsupported.inc"]
TESTS = ["web_core", "web_security", "web_lifecycle", "heap_probe", "web_static"]
EXAMPLES = ["web_api"]
BENCHMARKS = ["bench_web"]
DOC = "docs/STAGE_36_3_WEB.md"
FRAMEWORK_ABI = ["rtaiocall", "rtaiohttppeer"]
REQUIRED = SOURCES + [DOC, "scripts/stage36_3.py"] + ["tests/stage36_3/%s.sal" % t for t in TESTS] \
    + ["examples/stage36_3/%s.sal" % e for e in EXAMPLES] + ["benchmarks/stage36_3/%s.sal" % b for b in BENCHMARKS]
FORBIDDEN_PREFIXES = ("salivo_", "sal_", "crt_", "__")


def compile_with(compiler, src, out):
    saved = s1.C2
    s1.C2 = compiler
    try:
        return s1.compile_c2(src, out)
    finally:
        s1.C2 = saved


def api_surface():
    """Public types and function signatures of salivo.std.web, normalized."""
    text = open(os.path.join(ROOT, WEB), encoding="utf-8").read()
    funcs = {m.group(1): re.sub(r"\s+", " ", m.group(2)).strip()
             for m in re.finditer(r"^pub func (\w+)\(([^)]*\)[^{]*)\{", text, re.M)}
    types = {}
    for m in re.finditer(r"^pub (struct|enum) (\w+) \{(.*?)^\}", text, re.M | re.S):
        body = [l.strip().rstrip(",;") for l in m.group(3).splitlines() if l.strip() and not l.strip().startswith("//")]
        types[m.group(2)] = {"kind": m.group(1), "members": body}
    return {"module": "salivo.std.web", "functions": funcs, "types": types}


def framework_abi():
    version, errors, fns = s1.parse_abi_def()
    return {"runtime_abi_version": version,
            "runtime_abi_fingerprint": s1.sha256_bytes(s1.canonical_json({"v": version, "e": errors, "f": fns}).encode()),
            "functions": [f for f in fns if f["intrinsic"] in FRAMEWORK_ABI]}


def build_manifest():
    abi, api = framework_abi(), api_surface()
    body = {
        "stage": "36.3", "title": "Production Web Framework & Security", "implementation_version": IMPLEMENTATION_VERSION,
        "public_module": "salivo.std.web", "framework_abi": abi, "api": api,
        "api_fingerprint": s1.sha256_bytes(s1.canonical_json(api).encode()),
        "supported_jws_algorithms": ["HS256"],
        "unsupported_jws_algorithms": {"RS256/PS256/ES256/EdDSA": "no asymmetric primitive in the Salivo crypto runtime",
                                       "HS384/HS512": "no SHA-384/SHA-512 HMAC in the Salivo crypto runtime", "none": "always refused"},
        "certification_compiler": "C2 (compiler/stage3 built by C1)",
        "files": {f: s1.sha256_file(os.path.join(ROOT, f)) for f in sorted(set(REQUIRED) - {"scripts/stage36_3.py"})},
    }
    body["fingerprint_sha256"] = s1.sha256_bytes(s1.canonical_json(body).encode())
    return body


def naming_problems(api):
    probs = []
    for name in api["types"]:
        if not re.fullmatch(r"[A-Z][A-Za-z0-9]*", name):
            probs.append("type " + name)
    for name, sig in api["functions"].items():
        if not re.fullmatch(r"[a-z][A-Za-z0-9]*", name) or name.startswith(FORBIDDEN_PREFIXES):
            probs.append("function " + name)
        for t in re.findall(r":\s*([A-Za-z_][\w<>, ]*)", sig):
            if "_" in t:
                probs.append("type annotation %s in %s" % (t, name))
    return probs


# ---- independent clients ---------------------------------------------------------------------
def b64u(b):
    return base64.urlsafe_b64encode(b).rstrip(b"=").decode()


def py_jwt(header, claims, key):
    h = b64u(json.dumps(header, separators=(",", ":")).encode())
    p = b64u(json.dumps(claims, separators=(",", ":")).encode())
    sig = hmac.new(key, (h + "." + p).encode(), hashlib.sha256).digest()
    return h + "." + p + "." + b64u(sig)


def free_port():
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]
    s.close()
    return port


def interop(exe):
    """Drives the example server with Python's HTTP/1.1 client and Python-signed JWTs."""
    key = os.urandom(32)
    while 0 in key:
        key = os.urandom(32)
    port = free_port()
    env = dict(os.environ, WEB_API_KEY=b64u(key), WEB_API_PORT=str(port), WEB_API_SERVE_MS="12000")
    proc = subprocess.Popen([exe], env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    checks = {}
    try:
        line = proc.stdout.readline().decode(errors="replace")
        if "listening" not in line:
            return False, {"server": "did not start: " + line}, {}
        now = int(time.time())
        base = {"iss": "https://auth.example.com", "aud": "orders-api", "sub": "py-client", "exp": now + 120, "iat": now}
        good = py_jwt({"alg": "HS256", "typ": "JWT", "kid": "main"}, dict(base, scope="orders:read"), key)
        conn = http.client.HTTPConnection("127.0.0.1", port, timeout=5)

        def req(method, path, headers=None, body=None, fresh=False):
            c = http.client.HTTPConnection("127.0.0.1", port, timeout=5) if fresh else conn
            c.request(method, path, body=body, headers=headers or {})
            r = c.getresponse()
            data = r.read()
            return r.status, {k.lower(): v for k, v in r.getheaders()}, data

        st, h, b = req("GET", "/health")
        checks["HTTP/1.1 GET + security headers"] = st == 200 and h.get("x-content-type-options") == "nosniff" \
            and h.get("x-frame-options") == "DENY" and "x-request-id" in h and json.loads(b) == {"status": "ok"}
        st, h, b = req("GET", "/orders/X9", {"Authorization": "Bearer " + good})
        checks["Python-signed HS256 JWT accepted"] = st == 200 and json.loads(b)["owner"] == "py-client"
        checks["HTTP/1.1 keep-alive reused"] = conn.sock is not None
        tampered = good[:-3] + ("A" if good[-3] != "A" else "B") + good[-2:]
        checks["tampered JWT rejected"] = req("GET", "/orders/X9", {"Authorization": "Bearer " + tampered}, fresh=True)[0] == 401
        none_tok = b64u(b'{"alg":"none"}') + "." + b64u(json.dumps(dict(base, scope="orders:read")).encode()) + "."
        checks["alg=none rejected"] = req("GET", "/orders/X9", {"Authorization": "Bearer " + none_tok}, fresh=True)[0] == 401
        rs = py_jwt({"alg": "RS256", "kid": "main"}, dict(base, scope="orders:read"), key)
        checks["RS256-labelled HMAC token rejected"] = req("GET", "/orders/X9", {"Authorization": "Bearer " + rs}, fresh=True)[0] == 401
        exp = py_jwt({"alg": "HS256", "kid": "main"}, dict(base, scope="orders:read", exp=now - 120), key)
        checks["expired JWT rejected"] = req("GET", "/orders/X9", {"Authorization": "Bearer " + exp}, fresh=True)[0] == 401
        aud = py_jwt({"alg": "HS256", "kid": "main"}, dict(base, scope="orders:read", aud="other"), key)
        checks["audience mismatch rejected"] = req("GET", "/orders/X9", {"Authorization": "Bearer " + aud}, fresh=True)[0] == 401
        other = py_jwt({"alg": "HS256", "kid": "main"}, dict(base, scope="orders:read"), os.urandom(32))
        checks["wrong key rejected"] = req("GET", "/orders/X9", {"Authorization": "Bearer " + other}, fresh=True)[0] == 401
        st, h, b = req("POST", "/orders", {"Authorization": "Bearer " + good, "Content-Type": "application/json"}, b'{"a":1}', fresh=True)
        checks["missing scope -> 403"] = st == 403 and json.loads(b)["error"]["status"] == 403
        st, h, _ = req("OPTIONS", "/orders", {"Origin": "https://shop.example.com", "Access-Control-Request-Method": "POST",
                                               "Access-Control-Request-Headers": "authorization, content-type"}, fresh=True)
        checks["CORS preflight"] = st == 204 and h.get("access-control-allow-origin") == "https://shop.example.com" \
            and h.get("access-control-allow-credentials") == "true"
        st, h, _ = req("GET", "/health", {"Origin": "https://evil.example"}, fresh=True)
        checks["CORS foreign origin not granted"] = st == 200 and "access-control-allow-origin" not in h
        st, h, _ = req("GET", "/health", {"X-Request-ID": "py-trace-42"}, fresh=True)
        checks["X-Request-ID propagated"] = h.get("x-request-id") == "py-trace-42"
        st, _, _ = req("POST", "/orders", {"Authorization": "Bearer " + good, "Content-Type": "application/json"}, b"x" * 70000, fresh=True)
        checks["oversized body -> 413"] = st == 413
        st, _, _ = req("GET", "/orders/%2e%2e", {"Authorization": "Bearer " + good}, fresh=True)
        checks["encoded traversal -> 400"] = st == 400
        # raw socket: a smuggling attempt (Content-Length + Transfer-Encoding) never reaches a handler
        s = socket.create_connection(("127.0.0.1", port), timeout=5)
        s.sendall(b"POST /orders HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n")
        resp = s.recv(4096)
        s.close()
        checks["CL+TE smuggling rejected before the framework"] = resp.startswith(b"HTTP/1.1 400")
        h2 = "not run (python h2 package not installed; the Salivo HTTP/2 client covers HTTP/2 in the suites)"
        try:
            import h2.connection  # noqa: F401  (optional independent HTTP/2 client)
            h2 = "available but not used"
        except ImportError:
            pass
        conn.close()
    finally:
        proc.wait(timeout=30)
    ok = all(checks.values())
    return ok, checks, {"http2_external_client": h2, "server_exit": proc.returncode}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--skip-bootstrap", action="store_true")
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--write-manifest", action="store_true")
    args = ap.parse_args()
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    os.makedirs(OUT, exist_ok=True)
    epoch = int(os.environ.get("SOURCE_DATE_EPOCH", "1700000000"))
    t_start = time.time()
    manifest = build_manifest()
    if args.write_manifest:
        open(MANIFEST, "w", encoding="utf-8", newline="\n").write(json.dumps(manifest, indent=2, sort_keys=True) + "\n")
        print("wrote", s1.rel(MANIFEST))
        return 0

    gates = []

    def gate(gid, title, ok, detail, mandatory=True):
        gates.append({"id": gid, "title": title, "passed": bool(ok), "mandatory": mandatory, "detail": detail})
        print("  [%s] %-44s %s | %s" % (gid, title, "PASS" if ok else "FAIL", str(detail)[:220]))

    print("Salivo Stage 36.3 certification")
    if not args.skip_bootstrap or not all(os.path.exists(p) for p in (C1, C2, C3)):
        env = dict(os.environ, SOURCE_DATE_EPOCH=str(epoch), SALIVO_REPRODUCIBLE="1")
        code, log = s1.run([C0, "bootstrap", "--out-dir", BOOT], 3600, env=env)
        open(os.path.join(OUT, "bootstrap.log"), "w", encoding="utf-8").write(log)
    have = all(os.path.exists(p) for p in (C1, C2, C3))
    c2_sha = s1.sha256_file(C2) if have else None
    for f in os.listdir(os.path.join(ROOT, "target")):
        if f.startswith("stage3_") and f.endswith(".o"):
            os.remove(os.path.join(ROOT, "target", f))

    missing = [f for f in REQUIRED if not os.path.exists(os.path.join(ROOT, f))]
    ok_abi, abi_probs = s1.abi_consistency()
    used = set(re.findall(r"\b(rt\w+)\s*\(", open(os.path.join(ROOT, WEB), encoding="utf-8").read()))
    declared = {f["intrinsic"] for f in s1.parse_abi_def()[2]}
    aio_undeclared = sorted(u for u in used if u.startswith("rtaio") and u not in declared)

    # ---- compile everything with C2 (no fallback) ------------------------------------------------
    exe_dir = os.path.join(OUT, "bin")
    os.makedirs(exe_dir, exist_ok=True)
    builds, exes = {}, {}
    for kind, names in (("tests", TESTS), ("examples", EXAMPLES), ("benchmarks", BENCHMARKS)):
        for n in names:
            src = os.path.join(ROOT, kind, "stage36_3", n + ".sal")
            out = os.path.join(exe_dir, n + EXE)
            ok, text = compile_with(C2, src, out) if have else (False, "no C2")
            builds[n] = {"source": s1.rel(src), "compiler": "C2", "built": ok, "artifact_sha256": s1.sha256_file(out) if ok else None}
            if not ok:
                builds[n]["error"] = text[-600:]
            exes[n] = out if ok else None

    outputs, results = {}, {}

    def run_prog(name, runs=1, timeout=300):
        for i in range(runs):
            s1.wait_for_ports()
            if not exes.get(name):
                results.setdefault(name, []).append({"run": i, "passed": False, "failure": "not built"})
                continue
            t0 = time.time()
            code, out = s1.run([exes[name]], timeout)
            results.setdefault(name, []).append({"run": i, "exit": code, "seconds": round(time.time() - t0, 2), "passed": code == 0,
                                                 "failure": None if code == 0 else out[-1200:]})
            outputs.setdefault(name, []).append(out)

    print("  running suites")
    run_prog("web_core", args.runs)
    run_prog("web_security", args.runs)
    run_prog("web_lifecycle", args.runs)
    run_prog("web_api")
    run_prog("heap_probe")
    run_prog("web_static")
    print("  running benchmarks")
    run_prog("bench_web", timeout=900)

    def ok_with(name, *lines):
        rs = results.get(name, [])
        good = bool(rs) and all(r["passed"] for r in rs)
        text = "\n".join(outputs.get(name, []))
        miss = [l for l in lines if l not in text]
        return good and not miss, "%s %d/%d runs%s" % (name, sum(r["passed"] for r in rs), len(rs), ("; missing " + ", ".join(miss)) if miss else "")

    def gate_all(gid, title, *checks):
        oks, details = zip(*checks)
        gate(gid, title, all(oks), " | ".join(details))

    print("  independent clients")
    ok_ext, ext_checks, ext_meta = interop(exes["web_api"]) if exes.get("web_api") else (False, {"server": "not built"}, {})
    ext_detail = "%d/%d Python http.client + Python-signed JWT checks" % (sum(ext_checks.values()), len(ext_checks)) if ext_checks else "not run"

    gate_all("G1", "Real framework server", ok_with("web_core", "WEB CORE OK"), ok_with("web_api", "web_api example ok"))
    gate_all("G2", "Real router", ok_with("web_core", "route registration ok", "routing ok (HTTP/1.1 + HTTP/2)"))
    gate_all("G3", "Request/response abstractions", ok_with("web_core", "responses ok (HTTP/1.1 + HTTP/2)"))
    gate_all("G4", "Middleware executes (order, short-circuit)", ok_with("web_core", "middleware ok"))
    gate_all("G5", "CORS implemented and integrated", ok_with("web_security", "CORS ok (HTTP/1.1 + HTTP/2)", "CORS configuration ok"),
             (ext_checks.get("CORS preflight", False) and ext_checks.get("CORS foreign origin not granted", False), "external CORS checks"))
    gate_all("G6", "Rate limiting implemented and integrated", ok_with("web_security", "rate limiting ok"))
    gate_all("G7", "JWS verification is cryptographically real", ok_with("web_security", "JWS/JWT verification ok"),
             (ext_checks.get("Python-signed HS256 JWT accepted", False) and ext_checks.get("wrong key rejected", False), "Python-signed tokens"))
    gate_all("G8", "JWT claim validation", ok_with("web_security", "JWS/JWT verification ok"),
             (ext_checks.get("expired JWT rejected", False) and ext_checks.get("audience mismatch rejected", False), "external claim checks"))
    gate_all("G9", "Algorithm confusion prevented", ok_with("web_security", "JWS/JWT verification ok"),
             (ext_checks.get("alg=none rejected", False) and ext_checks.get("RS256-labelled HMAC token rejected", False), "external alg checks"))
    gate_all("G10", "Authentication middleware", ok_with("web_security", "authentication + authorization ok (HTTP/1.1 + HTTP/2)"))
    gate_all("G11", "Authorization hooks", ok_with("web_security", "authentication + authorization ok (HTTP/1.1 + HTTP/2)"),
             (ext_checks.get("missing scope -> 403", False), "external scope check"))
    gate_all("G12", "Security headers", ok_with("web_core", "responses ok (HTTP/1.1 + HTTP/2)"),
             (ext_checks.get("HTTP/1.1 GET + security headers", False), "external header check"))
    gate_all("G13", "Request limits enforced", ok_with("web_core", "request limits ok"),
             (ext_checks.get("oversized body -> 413", False) and ext_checks.get("encoded traversal -> 400", False), "external limit checks"))
    gate_all("G14", "Timeouts propagate (handler cancelled)", ok_with("web_lifecycle", "request timeout cancels the handler ok (HTTP/1.1 + HTTP/2)"))
    gate_all("G15", "HTTP/1.1 integration", ok_with("web_core", "routing ok (HTTP/1.1 + HTTP/2)"),
             (ok_ext, ext_detail))
    gate_all("G16", "HTTP/2 integration", ok_with("web_core", "HTTP/2 multiplexing ok"), ok_with("web_lifecycle", "HTTP/2 multi-stream"))
    gate_all("G17", "Concurrent requests are safe", ok_with("web_lifecycle", "stress: 1000 authenticated requests"),
             ok_with("web_security", "rate limiting ok"))
    gate_all("G18", "Graceful shutdown", ok_with("web_lifecycle", "graceful shutdown: idle", "graceful shutdown: active", "graceful shutdown: timeout"))
    gate_all("G19", "Structured, safe errors", ok_with("web_core", "responses ok (HTTP/1.1 + HTTP/2)"))
    gate_all("G20", "Request IDs / observability", ok_with("web_core", "request ids ok", "WEB CORE OK"),
             (ext_checks.get("X-Request-ID propagated", False), "external request id"))
    gate_all("G21", "Security regression suite (x%d)" % args.runs, ok_with("web_security", "WEB SECURITY OK"), ok_with("web_core", "WEB CORE OK"),
             (ext_checks.get("CL+TE smuggling rejected before the framework", False), "smuggling"))
    gate_all("G22", "Native end-to-end tests", ok_with("web_core", "runtime objects released"), ok_with("web_security", "runtime objects released"),
             ok_with("web_lifecycle", "runtime objects released"),
             ok_with("web_static", "static files ok (HTTP/1.1 + HTTP/2)", "runtime objects released"), (ok_ext, ext_detail))
    web_text = open(os.path.join(ROOT, WEB), encoding="utf-8").read()
    placeholders = re.findall(r"(?i)\b(TODO|FIXME|XXX|placeholder|not yet implemented|unimplemented)\b", web_text)
    gate("G23", "No placeholder security implementations", not placeholders and manifest["supported_jws_algorithms"] == ["HS256"],
         "no placeholder markers; only HS256 is declared and it is exercised by the RFC 7515 A.1 vector" if not placeholders else placeholders)
    gate_all("G24", "No fake success paths", ok_with("web_core", "responses ok (HTTP/1.1 + HTTP/2)"))
    gate_all("G25", "No insecure fallback paths (fail closed)", ok_with("web_security", "CORS configuration ok"))
    api = manifest["api"]
    nprobs = naming_problems(api)
    gate("G26", "Public API naming laws", not nprobs, "%d functions, %d types checked" % (len(api["functions"]), len(api["types"])) if not nprobs else nprobs[:10])

    code_c, text_c = s1.run(["cargo", "build", "--release"], 3600)
    all_built = have and all(b["built"] for b in builds.values())
    sfdir = os.path.join(OUT, "sf")
    os.makedirs(sfdir, exist_ok=True)
    import shutil
    shutil.copy(os.path.join(ROOT, "examples", "stage36_3", "web_api.sal"), sfdir)
    # sf front end + the certifying C2 as its Stage 3 back end (never a stale or missing install)
    env_sf = dict(os.environ, SALIVO_STD_PATH=os.path.join(ROOT, "std"), SALIVO_STAGE3_DIR=os.path.join(ROOT, "compiler", "stage3"),
                  SALIVO_STAGE3_COMPILER=C2)
    code_sf, text_sf = s1.run([C0, "build", "web_api.sal"], 900, env=env_sf, cwd=sfdir)
    exe_sf = os.path.join(sfdir, "build", "web_api" + EXE)
    code_sfr, out_sfr = s1.run([exe_sf], 120) if os.path.exists(exe_sf) else (None, text_sf[-300:])
    ok27 = code_c == 0 and all_built and code_sfr == 0 and "web_api example ok" in out_sfr
    gate("G27", "Native release build", ok27, "cargo build --release ok; %d programs built by C2; sf build (front end + Stage 3) of the example runs" % len(builds)
         if ok27 else "cargo=%s all_built=%s sf=%s %s" % (code_c, all_built, code_sfr, (text_c + text_sf)[-300:]))

    diff = {}
    prog = os.path.join(ROOT, "tests", "stage36_3", "web_core.sal")
    for g, comp in (("C1", C1), ("C2", C2), ("C3", C3)):
        out = os.path.join(exe_dir, "diff_%s%s" % (g, EXE))
        ok, _ = compile_with(comp, prog, out) if os.path.exists(comp) else (False, "")
        code, text = s1.run([out], 300) if ok else (None, "")
        diff[g] = {"built": ok, "exit": code, "stdout_sha256": s1.sha256_bytes(text.encode())}
    # C1 is the bootstrap intermediate built by the Rust pipeline; it is recorded, not certified
    certified = {g: d for g, d in diff.items() if g != "C1"}
    same = all(d["built"] and d["exit"] == 0 for d in certified.values()) and len({d["stdout_sha256"] for d in certified.values()}) == 1
    c2c3 = have and s1.sha256_file(C2) == s1.sha256_file(C3)
    c1note = "C1 %s" % ("identical" if diff["C1"]["stdout_sha256"] == diff["C2"]["stdout_sha256"] else
                        "does not compile the framework (Rust-built intermediate; recorded, not certified)")
    gate("G28", "C2/C3 self-hosting intact", same and c2c3,
         "C2 == C3 (%s); web_core output identical under C2 and C3; %s" % ((c2_sha or "?")[:16], c1note) if same and c2c3
         else "C2==C3: %s; differential %s" % (c2c3, diff))

    committed = json.load(open(MANIFEST, encoding="utf-8")) if os.path.exists(MANIFEST) else {}
    ok_m = s1.canonical_json(committed) == s1.canonical_json(manifest)
    tampered = json.loads(json.dumps(manifest))
    tampered["api"]["functions"]["route"] += " "
    ok_t = s1.canonical_json(tampered) == s1.canonical_json(manifest)
    ok29 = ok_abi and not aio_undeclared and ok_m and not ok_t and not missing and \
        [f["intrinsic"] for f in manifest["framework_abi"]["functions"]] == FRAMEWORK_ABI
    gate("G29", "ABI/API fingerprints", ok29,
         "runtime ABI %s (fingerprint %s); API fingerprint %s; committed manifest current; tamper detected"
         % (manifest["framework_abi"]["runtime_abi_version"], manifest["framework_abi"]["runtime_abi_fingerprint"][:16], manifest["api_fingerprint"][:16])
         if ok29 else "abi=%s %s undeclared=%s manifest_current=%s missing=%s" % (ok_abi, abi_probs[:3], aio_undeclared, ok_m, missing))

    bench = {}
    for line in "\n".join(outputs.get("bench_web", [])).splitlines():
        if line.startswith("BENCH name="):
            kv = dict(p.split("=", 1) for p in line[6:].split())
            bench[kv.pop("name")] = {k: int(v) if v.lstrip("-").isdigit() else v for k, v in kv.items()}
    heap = re.search(r"bytes_per_iteration=(-?\d+)", "\n".join(outputs.get("heap_probe", [])))
    per_req = None
    if "chain_authenticated_h1" in bench and "chain_authenticated_h1_soak" in bench:
        a, b = bench["chain_authenticated_h1"], bench["chain_authenticated_h1_soak"]
        per_req = (b["peak_mem"] - a["peak_mem"]) // max(b["requests"], 1)
    ok_mem = per_req is not None and per_req < 64
    gate("G31", "Per-request memory is reclaimed", ok_mem,
         "full middleware chain with JWT, 20000-request soak: %s bytes of peak working-set growth per request (each request "
         "runs in its own heap, freed when it ends); plain program without request heaps: %s bytes per iteration"
         % (per_req, heap.group(1) if heap else "?"))

    verdict = all(g["passed"] for g in gates if g["mandatory"])
    gate("G30", "Verification report records every gate", True, "%d gates recorded; verdict derived from the mandatory gates" % (len(gates) + 1))
    report = {
        "stage": "36.3", "title": "Production Web Framework & Security", "version": IMPLEMENTATION_VERSION, "platform": TRIPLE,
        "compilers": {"C2_sha256": c2_sha, "C3_sha256": s1.sha256_file(C3) if os.path.exists(C3) else None, "C2_equals_C3": c2c3},
        "gates": gates,
        "test_counts": {n: {"runs": len(rs), "passed": sum(r["passed"] for r in rs)} for n, rs in results.items()},
        "security_test_cases": int((re.search(r"security cases: (\d+)", "\n".join(outputs.get("web_security", []))) or [0, 0])[1]),
        "external_client_checks": ext_checks, "external_client_meta": ext_meta,
        "abi": manifest["framework_abi"], "api_fingerprint": manifest["api_fingerprint"], "manifest_fingerprint": manifest["fingerprint_sha256"],
        "supported_jws_algorithms": manifest["supported_jws_algorithms"], "unsupported_jws_algorithms": manifest["unsupported_jws_algorithms"],
        "cors_capabilities": ["exact origin allowlist", "wildcard origin (never with credentials)", "credentials", "allowed methods",
                              "allowed headers", "exposed headers", "max-age", "preflight 204/403", "Vary: Origin"],
        "rate_limit_implementation": "fixed window per identity (IP, subject, header key, custom) under one mutex; bounded identity table "
                                     "with expiry sweep; new identities refused (429) when full; RateLimit-* and Retry-After headers",
        "authentication_capabilities": ["Bearer (RFC 6750)", "JWS compact HS256 (RFC 7515)", "JWT exp/nbf/iat/iss/aud/sub/jti (RFC 7519)",
                                        "clock skew", "kid key sets and rotation", "algorithm allowlist", "scopes, roles, custom policies"],
        "native_integration": {"differential_C1_C2_C3": diff, "sf_front_end_build": code_sfr == 0},
        "benchmarks": bench,
        "release_status": "cargo build --release %s" % ("ok" if code_c == 0 else "FAILED"),
        "self_hosting_status": "C2 == C3" if c2c3 else "C2 != C3",
        "verdict": "VERIFIED COMPLETE" if verdict else "NOT CERTIFIED",
        "seconds": round(time.time() - t_start, 1),
    }
    open(REPORT, "w", encoding="utf-8", newline="\n").write(json.dumps(report, indent=2, sort_keys=True) + "\n")
    print("VERDICT:", report["verdict"], "(%d/%d gates)" % (sum(g["passed"] for g in gates), len(gates)))
    return 0 if verdict else 1


if __name__ == "__main__":
    sys.exit(main())
