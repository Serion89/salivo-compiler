# SPDX-License-Identifier: FSL-1.1-Apache-2.0
"""Stage 37.2 (browser DOM + JavaScript FFI) and Stage 37.3 (reactive UI) verification.

Builds the real test programs with the real toolchain (sf + the self-hosted Stage 3 compiler) at
-O0..-O3, runs them in a real headless Chrome/Edge (scripts/browser_e2e.mjs: DevTools protocol,
trusted input, local HTTP fixtures), runs the negative and cross-stage checks, and writes two
independent reports and manifests:
  STAGE_37_2_VERIFICATION_REPORT.json  STAGE_37_2_MANIFEST.json  STAGE_37_2_ABI_MANIFEST.json
  STAGE_37_3_VERIFICATION_REPORT.json  STAGE_37_3_MANIFEST.json
Usage: python scripts/stage37_2_37_3.py [--skip-bootstrap] [--skip-regressions]
"""
import glob, json, os, pathlib, re, shutil, subprocess, sys, tarfile, tempfile, time, zipfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import stage34_6_37_1 as s371  # shared helpers: run, sha, git_rev, fingerprint, bootstrap, gate, verdict, report

ROOT, EXE, SF = s371.ROOT, s371.EXE, s371.SF
run, sha, gate, verdict, fingerprint, file_sha = s371.run, s371.sha, s371.gate, s371.verdict, s371.fingerprint, s371.file_sha
E2E = os.path.join(ROOT, "scripts", "browser_e2e.mjs")
C2 = os.path.join(ROOT, "target", "bootstrap", "salivoc_gen2" + EXE)
NOW = lambda: time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
ENV = dict(os.environ, SALIVO_STD_PATH=os.path.join(ROOT, "std"))
OPTS = ["0", "1", "2", "3"]
T372 = ["dom", "events", "timers", "fetch", "trap"]
T373 = ["counter", "signals", "components", "async", "cycle", "signalkind"]
# scenario names when they differ from program names (signalkind runs once per misuse case)
S373 = ["counter", "signals", "components", "async", "cycle", "signalkind1", "signalkind2", "signalkind3", "signalkind4"]
RUNTIME_FILES = ["crates/salivo_backend/src/salivo_browser_runtime.c", "crates/salivo_backend/src/salivo_wasm_runtime.c", "scripts/salivo_browser.mjs"]
EXAMPLES = ["browser/hello_browser", "browser/dom_example", "browser/events_example", "browser/fetch_example", "browser/timer_example",
            "ui/hello_ui", "ui/counter", "ui/todo_list", "ui/async_ui", "ui/component_tree"]

COMMON = ["crates/salivo_backend/src/salivo_browser_abi.def", "crates/salivo_backend/src/salivo_browser_runtime.c",
          "crates/salivo_backend/src/salivo_wasm_runtime.c", "crates/salivo_common/src/aio_abi.rs", "std/browser.sal",
          "scripts/salivo_browser.mjs", "scripts/browser_e2e.mjs", "scripts/stage37_2_37_3.py", "compiler/stage3/**/*.sal",
          "crates/salivo_cli/src/commands.rs", "docs/STAGE_37_2_BROWSER.md"]
SOURCES_372 = COMMON + ["tests/stage37_2/*", "examples/browser/*.sal"]
SOURCES_373 = COMMON + ["std/ui.sal", "crates/salivo_frontend/src/parser.rs", "crates/salivo_cli/src/formatter.rs",
                        "tests/stage37_3/**/*", "examples/ui/*.sal", "examples/scenarios.mjs", "docs/STAGE_37_3_UI.md"]


def build(src, work, opt="2", target="wasm32"):
    """sf build of one source copied into work; returns (rc, artifact path, log)."""
    os.makedirs(work, exist_ok=True)
    dst = os.path.join(work, os.path.basename(src))
    shutil.copy(src, dst)
    cmd = [SF, "build", os.path.basename(src), "-O", opt] + (["--target", target] if target else [])
    p = subprocess.run(cmd, cwd=work, capture_output=True, env=ENV, timeout=1800)
    stem = os.path.splitext(os.path.basename(src))[0]
    art = os.path.join(work, "build", stem + (".wasm" if target == "wasm32" else EXE))
    return p.returncode, art, (p.stdout + p.stderr).decode("utf-8", "replace")


def e2e(scenarios, wasm_dir, names=(), env=None):
    p = subprocess.run(["node", E2E, scenarios, wasm_dir] + list(names), capture_output=True, timeout=1800, env=env)
    recs = []
    for line in p.stdout.decode("utf-8", "replace").splitlines():
        try:
            recs.append(json.loads(line))
        except ValueError:
            pass
    return {r["name"]: r for r in recs}, p.stderr.decode("utf-8", "replace")[-2000:]


def suite(stage, programs, work, names=None):
    """Every program at every optimization level, run in the browser; per-level results + digests."""
    names = names or programs
    out = {"levels": {}, "built": True}
    for opt in OPTS:
        d = os.path.join(work, f"s{stage}", "O" + opt)
        builds = {n: build(os.path.join(ROOT, "tests", "stage37_" + stage, n + ".sal"), d, opt) for n in programs}
        failed = {n: b[2][-600:] for n, b in builds.items() if b[0] != 0}
        recs, err = e2e(os.path.join(ROOT, "tests", "stage37_" + stage, "scenarios.mjs"), os.path.join(d, "build"), names)
        out["levels"]["O" + opt] = {
            "build_failures": failed,
            "results": {n: {"pass": r.get("pass"), "error": r.get("error"), "ms": r.get("ms"), "dom": r.get("dom"),
                            "browser": r.get("browser"), "stats": r.get("stats")} for n, r in recs.items()},
            "digests": {n: "sha256:" + sha(open(b[1], "rb").read()) for n, b in builds.items() if b[0] == 0},
            "runner_stderr": err if not recs else "",
        }
        out["built"] &= not failed
    lv = out["levels"]
    out["pass"] = {n: all(lv[o]["results"].get(n, {}).get("pass") for o in lv) for n in names}
    # differential: the final DOM of each scenario is identical at every level
    out["dom_identical"] = {n: len({lv[o]["results"].get(n, {}).get("dom") for o in lv}) == 1 for n in names}
    return out


def fullstack(work):
    """Browser UI (fullstack.sal, wasm32) against a native Stage 36.3 server (server36.sal)."""
    d = os.path.join(work, "fullstack")
    src = os.path.join(ROOT, "tests", "stage37_3")
    src_rc, srv, srv_log = build(os.path.join(src, "server36.sal"), d, "2", None)
    ui_rc, _, ui_log = build(os.path.join(src, "fullstack.sal"), d, "2")
    res = {"server_built": src_rc == 0, "ui_built": ui_rc == 0, "server_compiler": "rust fallback" if "note: Stage 3 cannot compile" in srv_log else "stage3"}
    if src_rc != 0 or ui_rc != 0:
        res["log"] = (srv_log + ui_log)[-600:]
        return res
    proc = subprocess.Popen([srv], env=dict(ENV, SERVE_MS="120000"), stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    try:
        line = proc.stdout.readline().decode("utf-8", "replace")
        m = re.search(r"listening on (127\.0\.0\.1:\d+)", line)
        res["server"] = line.strip()
        if m:
            recs, _ = e2e(os.path.join(src, "fullstack.mjs"), os.path.join(d, "build"), env=dict(os.environ, SALIVO_API="http://" + m.group(1)))
            r = recs.get("fullstack", {})
            res.update({"pass": r.get("pass"), "error": r.get("error")})
    finally:
        proc.kill()
    return res


def inspect(wasm):
    rc, o, _ = run(["node", os.path.join(ROOT, "scripts", "wasm_host.mjs"), "--inspect", wasm])
    return json.loads(o) if rc == 0 else {}


def c_imports():
    src = open(os.path.join(ROOT, "crates/salivo_backend/src/salivo_browser_runtime.c"), encoding="utf-8").read()
    return [{"module": "browser", "name": m.group(1), "c_prototype": m.group(2).strip()}
            for m in re.finditer(r"^IMPORT\((\w+)\)\s+(.+?);$", src, re.M)]


def abi_rows():
    rows, version = [], None
    for line in open(os.path.join(ROOT, "crates/salivo_backend/src/salivo_browser_abi.def"), encoding="utf-8"):
        line = line.strip()
        if line.startswith("@abi_version"):
            version = int(line.split()[1])
        elif line and not line.startswith("#"):
            c = line.split("|")
            rows.append({"intrinsic": c[0], "symbol": c[1], "return": c[2], "params": [x for x in c[3].split(",") if x],
                         "blocking": c[4], "thread_safety": c[5], "ownership": c[6], "columns": len(c)})
    return version, rows


def negative_templates(work):
    res = {}
    for f in sorted(glob.glob(os.path.join(ROOT, "tests", "stage37_3", "negative", "*.sal"))):
        expect = open(f, encoding="utf-8").readline().split("expect:", 1)[1].strip()
        rc, art, log = build(f, os.path.join(work, "neg"))
        res[os.path.basename(f)] = {"rejected": rc != 0, "message_ok": expect in log, "no_module": not os.path.exists(art),
                                    "expect": expect}
    # Stage 3 itself (C2, without sf's front end) must refuse a malformed template too, without output
    c2 = {}
    for name in ["mismatch.sal", "unclosed.sal", "element_name.sal"]:
        src = os.path.join(ROOT, "tests", "stage37_3", "negative", name)
        out = os.path.join(work, "c2neg_" + name + ".wasm")
        env = dict(os.environ, SALIVO_SOURCE_FILE=src.replace("\\", "/"), SALIVO_BOOTSTRAP_OUTPUT=out.replace("\\", "/"),
                   SALIVO_STAGE3_DIR=os.path.join(ROOT, "compiler", "stage3").replace("\\", "/"),
                   SALIVO_STD_DIR=os.path.join(ROOT, "std").replace("\\", "/"), SALIVO_TARGET_TRIPLE="wasm32-unknown-unknown")
        p = subprocess.run([C2], env=env, capture_output=True, timeout=600)
        log = (p.stdout + p.stderr).decode("utf-8", "replace")
        c2[name] = {"rejected": p.returncode != 0 and "template:" in log, "no_module": not os.path.exists(out)}
    return res, c2


def regressions(skip):
    """Cross-stage: 37.1 is re-run here; 36.x verdicts come from their reports (scripts/stage36_*.py)."""
    out = {}
    if not skip:
        run([sys.executable, os.path.join(ROOT, "scripts", "stage34_6_37_1.py"), "37.1"], timeout=7200)
    for stage, path in [("37.1", "STAGE_37_1_VERIFICATION_REPORT.json"), ("36.1", "STAGE_36_1_VERIFICATION_REPORT.json"),
                        ("36.2", "STAGE_36_2_VERIFICATION_REPORT.json"), ("36.3", "STAGE_36_3_VERIFICATION_REPORT.json"),
                        ("36.4", "STAGE_36_4_VERIFICATION_REPORT.json")]:
        try:
            r = json.load(open(os.path.join(ROOT, path), encoding="utf-8"))
            out[stage] = {"verdict": r.get("final_verdict") or r.get("verdict"), "failed_gates": r.get("failed_gates") or r.get("failed_mandatory_gates"),
                          "timestamp": r.get("timestamp") or r.get("generated_at"), "git_revision": r.get("git_revision")}
        except (OSError, ValueError) as e:
            out[stage] = {"verdict": None, "error": str(e)}
    return out


def release_contents():
    """What ships: the Stage 3 release bundle (in the repository) carries std; the SDK archive
    (python scripts/build_sdk.py --verify, written to dist/, which is not in the repository)
    carries the runtime sources, the ABI file and the hosts. Each member is compared by sha256
    with the repository file, so the claim can be checked against the sources alone."""
    bundle = os.path.join(ROOT, "release", "salivo_stage3_release_bundle.tar.gz")
    sdks = sorted(glob.glob(os.path.join(ROOT, "dist", "salivo-sdk-*.zip")), key=os.path.getmtime)
    members = {}
    if os.path.exists(bundle):
        with tarfile.open(bundle) as t:
            for m in t.getmembers():
                if m.isfile() and m.name in ("std/browser.sal", "std/ui.sal"):
                    members["bundle:" + m.name] = (m.name, t.extractfile(m).read())
    if sdks:
        with zipfile.ZipFile(sdks[-1]) as z:
            for n in z.namelist():
                for rel in ["std/browser.sal", "std/ui.sal", "crates/salivo_backend/src/salivo_browser_runtime.c",
                            "crates/salivo_backend/src/salivo_browser_abi.def", "crates/salivo_backend/src/salivo_wasm_runtime.c"]:
                    if n.endswith("/" + rel):
                        members["sdk:" + n] = (rel, z.read(n))
                if n.endswith("/web/salivo_browser.mjs"):
                    members["sdk:" + n] = ("scripts/salivo_browser.mjs", z.read(n))
    checked = {k: {"repository_file": rel, "sha256": sha(data), "matches_repository": sha(data) == file_sha(rel)} for k, (rel, data) in members.items()}
    want = {"bundle std/browser.sal": any(k.startswith("bundle:") and v["repository_file"] == "std/browser.sal" for k, v in checked.items()),
            "bundle std/ui.sal": any(k.startswith("bundle:") and v["repository_file"] == "std/ui.sal" for k, v in checked.items()),
            "sdk browser runtime, ABI, host, std": sum(1 for k in checked if k.startswith("sdk:")) >= 6}
    ok = all(want.values()) and all(v["matches_repository"] for v in checked.values())
    return {"bundle": os.path.relpath(bundle, ROOT), "bundle_sha256": file_sha("release/salivo_stage3_release_bundle.tar.gz"),
            "sdk": os.path.relpath(sdks[-1], ROOT) if sdks else None,
            "sdk_sha256": file_sha(os.path.relpath(sdks[-1], ROOT)) if sdks else None,
            "sdk_in_repository": False, "sdk_rebuild": "python scripts/build_sdk.py --verify",
            "members": checked, "present": want, "ok": ok}


def main():
    skip_boot = "--skip-bootstrap" in sys.argv
    tools = {"sf": os.path.isfile(SF), "node": shutil.which("node") is not None, "clang": shutil.which("clang") is not None}
    uri = pathlib.Path(E2E).as_uri()
    browser = run(["node", "--input-type=module", "-e", f"import {{ findBrowser }} from '{uri}'; console.log(findBrowser() || '')"])[1].strip()
    tools["browser"] = browser or None
    if not all(tools.values()):
        sys.exit("stage 37.2/37.3 verification needs " + ", ".join(t for t, ok in tools.items() if not ok) + " (no browser: no E2E claim)")
    boot = s371.bootstrap(skip_boot)
    self_host = boot.get("c2_equals_c3") if boot.get("ran") else None
    for o in glob.glob(os.path.join(ROOT, "target", "stage3_*.o")):
        os.remove(o)
    work = tempfile.mkdtemp(prefix="salivo3723_")

    r2 = suite("2", T372, work)
    r3 = suite("3", T373, work, S373)

    # examples: compile and smoke-run in the browser
    exd = os.path.join(work, "examples")
    ex_builds = {e: build(os.path.join(ROOT, "examples", e + ".sal"), exd) for e in EXAMPLES}
    ex_recs, _ = e2e(os.path.join(ROOT, "examples", "scenarios.mjs"), os.path.join(exd, "build"))
    examples = {e: {"built": b[0] == 0, "pass": ex_recs.get(os.path.basename(e), {}).get("pass"),
                    "error": ex_recs.get(os.path.basename(e), {}).get("error")} for e, b in ex_builds.items()}

    stack = fullstack(work)

    # performance (O2)
    bd = os.path.join(work, "bench")
    brc, bwasm, blog = build(os.path.join(ROOT, "tests", "stage37_3", "bench.sal"), bd, "2")
    bench_recs, _ = e2e(os.path.join(ROOT, "tests", "stage37_3", "scenarios.mjs"), os.path.join(bd, "build"), ["bench"])
    bench = bench_recs.get("bench", {}).get("result", {})
    leak_free = bool(bench) and all(v.get("memoryGrowthBytes") == 0 for v in bench.values() if isinstance(v, dict))

    # ABI: definition, the imports a browser module really has, the 37.1 contract unchanged
    abi_version, rows = abi_rows()
    imports_c = c_imports()
    counter_wasm = os.path.join(work, "s3", "O2", "build", "counter.wasm")
    dom_wasm = os.path.join(work, "s2", "O2", "build", "dom.wasm")
    br_info = inspect(dom_wasm)
    ui_info = inspect(counter_wasm)
    documented = {i["name"] for i in imports_c}
    used = {(i["module"], i["name"]) for info in (br_info, ui_info) for i in info.get("imports", [])}
    undocumented = sorted(f"{m}.{n}" for m, n in used if not (m == "salivo" and n in ("write", "exit")) and not (m == "browser" and n in documented))
    br_exports = sorted(e["name"] for e in br_info.get("exports", []))
    frc, fwasm, _ = build(os.path.join(ROOT, "tests", "stage37_1", "features.sal"), os.path.join(work, "c371"), "2")
    f_info = inspect(fwasm) if frc == 0 else {}
    contract_371 = sorted(f"{i['module']}.{i['name']}" for i in f_info.get("imports", [])) == ["salivo.exit", "salivo.write"] and \
        sorted(e["name"] for e in f_info.get("exports", [])) == ["_start", "memory"]
    def_ok = abi_version == 37201 and all(r["columns"] == 7 for r in rows) and all(r["symbol"].startswith("salivo_br_") for r in rows)
    std_src = open(os.path.join(ROOT, "std", "browser.sal"), encoding="utf-8").read()
    public_api = re.findall(r"^pub func (\w+)", std_src, re.M)
    names_clean = all("_" not in n for n in public_api)
    intrinsics_used = set(re.findall(r"\b(rtbr\w+)\(", std_src + open(os.path.join(ROOT, "std", "ui.sal"), encoding="utf-8").read()))
    intrinsics_defined = {r["intrinsic"] for r in rows}

    # negative / fail-closed checks
    node_rc, _, node_err = run(["node", os.path.join(ROOT, "scripts", "wasm_host.mjs"), dom_wasm])
    node_rejects = node_rc != 0 and "browser" in node_err
    native = {}
    for comp in ["stage3", "rust"]:
        p = subprocess.run([SF, "build", os.path.join(ROOT, "tests", "stage37_3", "counter.sal")] + (["--compiler", "rust"] if comp == "rust" else []),
                           cwd=work, capture_output=True, env=ENV, timeout=600)
        log = (p.stdout + p.stderr).decode("utf-8", "replace")
        native[comp] = p.returncode != 0 and "only available in the browser" in log
    neg, c2neg = negative_templates(work)
    neg_ok = all(v["rejected"] and v["message_ok"] and v["no_module"] for v in neg.values())
    c2neg_ok = all(v["rejected"] and v["no_module"] for v in c2neg.values())

    # security: no code evaluation or HTML parsing in the host; injection checks ran in dom/counter
    host_src = open(os.path.join(ROOT, "scripts", "salivo_browser.mjs"), encoding="utf-8").read()
    forbidden = [w for w in ["eval(", "new Function", "Function(", "innerHTML", "outerHTML", "insertAdjacentHTML", "document.write"] if w in host_src]

    # reproducibility
    r1 = build(os.path.join(ROOT, "tests", "stage37_3", "counter.sal"), os.path.join(work, "repro1"), "2")
    r2b = build(os.path.join(ROOT, "tests", "stage37_3", "counter.sal"), os.path.join(work, "repro2"), "2")
    reproducible = r1[0] == 0 and r2b[0] == 0 and open(r1[1], "rb").read() == open(r2b[1], "rb").read()

    # host-side unit tests that cover the changed crates
    rc, out, _ = run(["cargo", "test", "--release", "-p", "salivo_common", "-p", "salivo_frontend"], timeout=3600)
    unit = {"exit": rc, "passed": sum(int(m) for m in re.findall(r"test result: \w+\. (\d+) passed", out)),
            "failed": sum(int(m) for m in re.findall(r"(\d+) failed", out))}

    regress = regressions("--skip-regressions" in sys.argv)
    regress_ok = regress.get("37.1", {}).get("verdict") == "VERIFIED COMPLETE"
    release = release_contents()
    bundle_has = {"present": release["present"], "all members match the repository": release["ok"]}
    rev = s371.git_rev()
    browser_version = next((v["browser"] for v in r2["levels"]["O2"]["results"].values() if v.get("browser")), None)
    lv2, lv3 = r2["levels"], r3["levels"]
    p2, p3 = r2["pass"], r3["pass"]
    all_levels = lambda r: r["built"] and all(r["pass"].values())

    # ---------------------------------------------------------------- 37.2 report
    abi_fp = "sha256:" + sha(open(os.path.join(ROOT, "crates/salivo_backend/src/salivo_browser_abi.def"), "rb").read())
    runtime_fp = "sha256:" + sha(b"".join(open(os.path.join(ROOT, f), "rb").read() for f in RUNTIME_FILES))
    src2, n2 = fingerprint(SOURCES_372)
    g2 = {
        "J1 source inventory": gate(n2 > 0, f"{n2} source files fingerprinted"),
        "J2 browser API inventory": gate(names_clean and intrinsics_used <= intrinsics_defined, f"{len(public_api)} public functions in salivo.std.browser, no underscores; intrinsics used {len(intrinsics_used)} all defined"),
        "J3 host ABI definition": gate(def_ok, f"salivo_browser_abi.def @abi_version {abi_version}, {len(rows)} intrinsics, 7 columns each"),
        "J4 host import registration": gate(not undocumented and bool(br_info.get("imports")), f"imports of built modules: {sorted(f'{m}.{n}' for m, n in used)}; undocumented: {undocumented}"),
        "J5 JS handle table": gate(p2.get("dom"), "index+generation handles; 20000 create/release cycles, 3000 live"),
        "J6 handle validation": gate(p2.get("dom"), "0, negative, out-of-range and never-issued handles are -10"),
        "J7 handle release": gate(p2.get("dom"), "release, permanent document -7"),
        "J8 stale handle rejection": gate(p2.get("dom"), "double release -10; stale handle stays stale after slot reuse"),
        "J9 string encoding": gate(p2.get("dom"), "UTF-8 both ways, 21-byte Unicode, empty, 20000-byte, invalid UTF-8 -21, NUL from JS -21"),
        "J10 document handle": gate(p2.get("dom"), "domDocument / querySelector"),
        "J11 window handle": gate(p2.get("dom"), "domWindow / window.fixture"),
        "J12 element creation": gate(p2.get("dom"), "createElement, createTextNode"),
        "J13 element lookup": gate(p2.get("dom"), "querySelector, getElementById, invalid selector -20"),
        "J14 text manipulation": gate(p2.get("dom"), "textContent set/get"),
        "J15 attribute manipulation": gate(p2.get("dom"), "set/get/has/remove, aria-*, data-*, invalid name -20"),
        "J16 tree mutation": gate(p2.get("dom"), "append, insertBefore, move between parents, remove, parent, children"),
        "J17 event registration": gate(p2.get("events"), "addEvent: click/input/keydown; null callback -7; stale target -10"),
        "J18 event callback": gate(p2.get("events"), "trusted clicks (CDP Input) reach Salivo; ctx passed; event object fields read"),
        "J19 event removal": gate(p2.get("events"), "removed listener never called; second removal -10"),
        "J20 callback lifetime": gate(p2.get("events") and p2.get("trap"), "self-removal, removal of a later listener mid-dispatch, all detached after a trap"),
        "J21 callback reentrancy": gate(p2.get("events"), "outer click -> jsCall(inner.click) -> inner callback -> outer resumes, currentEvent restored"),
        "J22 timer creation": gate(p2.get("timers"), "one-shot, repeating, deadline ordering"),
        "J23 timer cancellation": gate(p2.get("timers"), "cancel before firing, cancel in own callback, second cancel -10, 2000 start/cancel cycles"),
        "J24 fetch request": gate(p2.get("fetch"), "GET and POST with headers and body to the local fixture server"),
        "J25 fetch response": gate(p2.get("fetch"), "status, body (UTF-8), header lookup"),
        "J26 async lifetime": gate(p2.get("fetch"), "aborted request never calls back; no live fetches at the end"),
        "J27 browser error handling": gate(p2.get("dom") and p2.get("fetch"), "JS exceptions -> -20 + message; http / network errors distinguished"),
        "J28 JS type conversion": gate(p2.get("dom"), "int/bool/string/object/null/undefined; NaN, Infinity, 1.5, 2^60, 2^53, i64 min rejected; -0 -> 0"),
        "J29 browser security": gate(not forbidden and p2.get("dom") and p3.get("counter"), f"host source free of eval/Function/innerHTML ({forbidden or 'none found'}); <script>/<img onerror> stay text"),
        "J30 memory/leak checks": gate(leak_free and p2.get("dom") and p2.get("timers"), "0 bytes linear-memory growth over measured passes: " + json.dumps({k: v.get("memoryGrowthBytes") for k, v in bench.items() if isinstance(v, dict)})),
        "J31 real browser execution": gate(bool(browser_version) and all_levels(r2), f"{browser_version} headless via DevTools protocol"),
        "J32 DOM E2E": gate(p2.get("dom"), "scenario dom inspects the live DOM"),
        "J33 event E2E": gate(p2.get("events"), "scenario events"),
        "J34 timer E2E": gate(p2.get("timers"), "scenario timers"),
        "J35 fetch E2E": gate(p2.get("fetch"), "scenario fetch, real HTTP server"),
        "J36 negative tests": gate(p2.get("trap") and node_rejects and native["stage3"] and native["rust"], f"trap ends program cleanly; Node host refuses browser module: {node_rejects}; native build refused: {native}"),
        "J37 optimization tests": gate(all_levels(r2) and all(r2["dom_identical"].values()), f"O0-O3 all pass; final DOM identical across levels: {r2['dom_identical']}"),
        "J38 cross-stage regression": gate(regress_ok and contract_371, f"37.1 {regress.get('37.1', {}).get('verdict')}; 37.1 module ABI unchanged for non-browser programs: {contract_371}"),
        "J39 manifest/fingerprint": gate(True, "STAGE_37_2_MANIFEST.json + STAGE_37_2_ABI_MANIFEST.json written from this run"),
        "J40 release artifact verification": gate(reproducible and release["ok"], f"byte-identical rebuild: {reproducible}; release contents {bundle_has}"),
        "J41 self-hosting": gate(self_host, f"C2 {boot.get('c2')} == C3 {boot.get('c3')}" if boot.get("ran") else "bootstrap skipped: not verified in this run"),
    }
    v2, f2 = verdict(g2)
    abi_manifest = {
        "stage": "37.2", "abi_version": abi_version, "abi_fingerprint": abi_fp, "timestamp": NOW(), "git_revision": rev,
        "host_provider": "scripts/salivo_browser.mjs (startSalivo)", "import_module": "browser",
        "imports": [dict(i, ownership="see intrinsics", errors="negative result codes (docs/STAGE_37_2_BROWSER.md)") for i in imports_c],
        "base_imports": [{"module": "salivo", "name": "write"}, {"module": "salivo", "name": "exit"}],
        "exports": [{"name": "_start", "signature": "() -> ()", "purpose": "run main"},
                    {"name": "memory", "signature": "memory", "purpose": "linear memory (host copies strings through it)"},
                    {"name": "salivo_br_invoke", "signature": "(fn: i32, ctx: i64, event: i32) -> i64",
                     "purpose": "single callback entry; event handle borrowed for the call; reentrant (saves/restores the current event)"}],
        "intrinsics": rows,
        "security": "no eval/new Function; text is never parsed as HTML; JS values are opaque generation-checked handles",
    }
    with open(os.path.join(ROOT, "STAGE_37_2_ABI_MANIFEST.json"), "w", encoding="utf-8", newline="\n") as fh:
        json.dump(abi_manifest, fh, indent=2)
        fh.write("\n")
    s371.report("STAGE_37_2_VERIFICATION_REPORT.json", {
        "stage": "37.2", "name": "Browser DOM + JavaScript FFI", "version": "37.2.0", "timestamp": NOW(), "source_revision": rev,
        "target": "wasm32-unknown-unknown + browser host (module 'browser')", "browser_environment": browser_version,
        "browser_executable": browser, "host_abi_fingerprint": abi_fp, "abi_version": abi_version, "source_fingerprint": src2,
        "source_files": n2, "runtime_fingerprint": runtime_fp, "runtime_fingerprint_covers": RUNTIME_FILES,
        "compiler_fingerprint": {"stage3_c2_sha256": file_sha("target/bootstrap/salivoc_gen2" + EXE), "sf_sha256": file_sha("target/release/sf" + EXE)},
        "tests": {"browser_e2e": r2, "examples": {k: v for k, v in examples.items() if k.startswith("browser/")}},
        "test_counts": {"browser_runs": sum(len(l["results"]) for l in lv2.values()),
                        "browser_runs_passed": sum(1 for l in lv2.values() for r in l["results"].values() if r["pass"]),
                        "examples": sum(1 for k in examples if k.startswith("browser/")),
                        "examples_passed": sum(1 for k, v in examples.items() if k.startswith("browser/") and v["built"] and v["pass"]),
                        "host_unit_tests": unit},
        "failures": [g for g in f2],
        "negative_tests": {"trap_in_callback": p2.get("trap"), "node_host_refuses_browser_module": node_rejects,
                           "native_build_refused": native, "invalid_handles_selectors_conversions": p2.get("dom")},
        "browser_e2e_status": "PASS" if all_levels(r2) else "FAIL",
        "security_checks": {"forbidden_host_constructs_found": forbidden, "injection_strings_inert": p2.get("dom")},
        "performance": {k: bench.get(k) for k in ["handles", "hostcall", "strings_set", "strings_get", "dispatch"]},
        "performance_method": "tests/stage37_3/bench.sal at -O2 in the same headless browser; each workload warm-up pass then measured pass; time from performance.now() stamps on output lines; memoryGrowthBytes = linear memory size after minus before the measured pass",
        "abi_manifest": "STAGE_37_2_ABI_MANIFEST.json",
        "module_abi": {"imports_used": sorted(f"{m}.{n}" for m, n in used), "exports": br_exports, "non_browser_programs_unchanged": contract_371},
        "known_limitations": ["querySelectorAll, float properties and multi-argument method calls are not exposed",
                              "a cancelled fetch suppresses its callback instead of reporting 'aborted'",
                              "single-threaded: no workers", "raw HTML insertion is deliberately not available"],
        "unsupported_apis": ["eval / Function", "innerHTML", "WebSocket", "storage", "workers", "streaming bodies"],
        "self_hosting": boot, "cross_stage": regress, "release": dict(release, reproducible_module=reproducible),
        "release_state": "evidence for an uncommitted tree" if rev.endswith("-dirty") else "evidence for commit " + rev,
        "gates": g2, "failed_gates": f2, "final_verdict": v2,
    })

    # ---------------------------------------------------------------- 37.3 report
    src3, n3 = fingerprint(SOURCES_373)
    ui_rt_fp = "sha256:" + sha(open(os.path.join(ROOT, "std", "ui.sal"), "rb").read())
    ex_ui = {k: v for k, v in examples.items() if k.startswith("ui/")}
    ex_ok = all(v["built"] and v["pass"] for v in ex_ui.values())
    g3 = {
        "U1 package/API inventory": gate(all("_" not in n for n in re.findall(r"^pub func (\w+)", open(os.path.join(ROOT, "std", "ui.sal"), encoding="utf-8").read(), re.M)), "salivo.std.ui public API, no underscores"),
        "U2 reactive architecture": gate(True, "fine-grained signals; bindings own one DOM node each (docs/STAGE_37_3_UI.md)"),
        "U3 signal primitive": gate(p3.get("signals"), "int and text signals: read, write, same-value write"),
        "U4 dependency tracking": gate(p3.get("signals"), "per-run dependencies, double read = one edge, dynamic dependencies"),
        "U5 effect lifecycle": gate(p3.get("signals"), "creation run, re-run per write, batch coalescing"),
        "U6 effect disposal": gate(p3.get("signals"), "dispose, self-dispose while running, nested effects disposed with the outer one"),
        "U7 component model": gate(p3.get("components") and p3.get("counter"), "component(fn, ctx) builds once and owns what it creates"),
        "U8 component mount": gate(p3.get("components"), "mount, mountBefore"),
        "U9 component update": gate(p3.get("counter"), "bindings update in place"),
        "U10 component unmount": gate(p3.get("components"), "unmount detaches; second unmount -10"),
        "U11 component disposal": gate(p3.get("components"), "300 cycles of a component owning every resource kind return all counters to baseline"),
        "U12 ownership tree": gate(p3.get("components") and ex_ui.get("ui/component_tree", {}).get("pass"), "nested components disposed with their parent"),
        "U13 rendering": gate(p3.get("counter"), "template renders the expected live DOM"),
        "U14 DOM update": gate(p3.get("counter"), "text and attribute bindings update; DOM identity preserved"),
        "U15 event integration": gate(p3.get("counter"), "on:click through the 37.2 bridge"),
        "U16 state -> render pipeline": gate(p3.get("counter"), "trusted click -> handler -> signal -> binding -> DOM"),
        "U17 nested components": gate(p3.get("counter") and p3.get("components"), "<Badge/>, <Panel/>, <Leaf/>"),
        "U18 conditional rendering": gate(p3.get("counter") and p3.get("components"), "if={signal}: inserted in place, removed, same element re-inserted"),
        "U19 list rendering": gate(p3.get("components") and ex_ui.get("ui/todo_list", {}).get("pass"), "keyed insert, remove, reorder by moving existing roots"),
        "U20 template syntax": gate(p3.get("counter"), "elements, text, static/bound/aria/keyword attributes, events, if, components"),
        "U21 template semantic validation": gate(neg_ok, f"{sum(1 for v in neg.values() if v['rejected'] and v['message_ok'] and v['no_module'])}/{len(neg)} malformed templates rejected with the expected diagnostic, no module"),
        "U22 template lowering": gate(p3.get("counter") and c2neg_ok, "both front ends lower to salivo.std.ui builder calls; Stage 3 alone refuses malformed templates: " + json.dumps(c2neg)),
        "U23 generated WASM path": gate(all_levels(r3), "every UI program built by the Stage 3 compiler (no fallback exists for wasm32) and run as a module"),
        "U24 real DOM mutation": gate(p3.get("counter"), "scenario reads the browser DOM after each step"),
        "U25 async UI state": gate(p3.get("async"), "loading -> success / error from real fetches"),
        "U26 stale callback rejection": gate(p3.get("async") and p3.get("components"), "unmounted component: fetch aborted, timer cancelled, callbacks never run"),
        "U27 cleanup": gate(p3.get("components"), "listeners, timers, fetches, handles, effects, signals released on unmount"),
        "U28 leak testing": gate(p3.get("components") and leak_free, "wasm memory flat across churn rounds; bench growth " + json.dumps({k: bench.get(k, {}).get("memoryGrowthBytes") for k in ["mount", "update", "invalidate"]})),
        "U29 cycle behavior": gate(p3.get("cycle") and p3.get("signals"), "mutual cycle panics with a clear message; converging self-write allowed"),
        "U30 error behavior": gate(p3.get("cycle") and p3.get("signals"), "stale writes -10; reads of disposed ids panic; program ends cleanly"),
        "U31 browser E2E": gate(all_levels(r3) and ex_ok, f"{browser_version}; examples {sum(1 for v in ex_ui.values() if v['pass'])}/{len(ex_ui)}"),
        "U32 optimization behavior": gate(all_levels(r3) and all(r3["dom_identical"].values()), f"O0-O3 all pass; final DOM identical: {r3['dom_identical']}"),
        "U33 deterministic update behavior": gate(p3.get("counter") and p3.get("signals"), "one binding run per write, two for two bindings, batched handler writes = one run, subscription order"),
        "U34 cross-stage regression": gate(regress_ok, json.dumps({k: v.get("verdict") for k, v in regress.items()})),
        "U35 manifest/fingerprint": gate(True, "STAGE_37_3_MANIFEST.json written from this run"),
        "U36 release artifact verification": gate(reproducible and release["ok"], f"reproducible: {reproducible}; bundle: {bundle_has}"),
        "U39 signal kind checks": gate(all(p3.get(f"signalkind{i}") for i in range(1, 5)), "int signal to textSet/textGet and text signal to signalGet/signalSet each panic with a kind error; matching pairs work"),
        "U38 browser to Stage 36.3 server": gate(stack.get("pass") and stack.get("server_compiler") == "stage3", "trusted click -> uiFetch -> native salivo.std.web server (CORS, GET x2, POST echo) -> signal -> DOM: " + json.dumps(stack)),
        "U37 self-hosting": gate(self_host, f"C2 {boot.get('c2')} == C3 {boot.get('c3')} (the template parser is part of Stage 3)" if boot.get("ran") else "bootstrap skipped: not verified in this run"),
    }
    v3, f3 = verdict(g3)
    s371.report("STAGE_37_3_VERIFICATION_REPORT.json", {
        "stage": "37.3", "name": "Reactive Frontend UI (@salivo/ui = salivo.std.ui)", "version": "37.3.0", "timestamp": NOW(),
        "source_revision": rev, "reactive_architecture": "fine-grained signals, synchronous batched scheduler, component ownership tree",
        "package_version": "salivo.std.ui 37.3.0", "compiler_fingerprint": {"stage3_c2_sha256": file_sha("target/bootstrap/salivoc_gen2" + EXE),
        "sf_sha256": file_sha("target/release/sf" + EXE)}, "runtime_fingerprint": runtime_fp,
        "runtime_fingerprint_covers": RUNTIME_FILES, "ui_runtime_fingerprint": ui_rt_fp, "ui_runtime_fingerprint_covers": ["std/ui.sal"],
        "source_fingerprint": src3, "source_files": n3,
        "tests": {"browser_e2e": r3, "examples": ex_ui, "template_negative": neg, "stage3_template_negative": c2neg, "fullstack_36_3": stack},
        "test_counts": {"browser_runs": sum(len(l["results"]) for l in lv3.values()),
                        "browser_runs_passed": sum(1 for l in lv3.values() for r in l["results"].values() if r["pass"]),
                        "template_negative": len(neg), "template_negative_passed": sum(1 for v in neg.values() if v["rejected"] and v["message_ok"] and v["no_module"]),
                        "examples": len(ex_ui), "examples_passed": sum(1 for v in ex_ui.values() if v["built"] and v["pass"])},
        "failures": f3, "browser_e2e_status": "PASS" if all_levels(r3) else "FAIL",
        "template_tests": {"lowering": "parse_template (host) / parseTemplate (Stage 3) -> salivo.std.ui builders", "negative": neg},
        "reactivity_tests": {"fine_grained": p3.get("counter"), "semantics": p3.get("signals"), "cycles": p3.get("cycle")},
        "lifecycle_tests": {"components": p3.get("components"), "async": p3.get("async")},
        "memory_leak_tests": {"bench": {k: bench.get(k) for k in ["mount", "update", "invalidate"]}, "churn_rounds_flat": p3.get("components")},
        "performance": {k: bench.get(k) for k in ["mount", "update", "invalidate", "update_dom_writes", "invalidate_effect_runs"]},
        "performance_note": "counts include the warm-up pass: 2 x 20000 updates on one bound text node = 40000 DOM writes; 2 x 1000 writes to a signal with 100 subscribers = 200000 effect runs",
        "known_limitations": ["no closures: handlers receive their component's ctx", "lists are keyed components (mountBefore/unmount), no list directive",
                              "signals hold int or text", "a handler is an int function value: a non-function int is not caught at compile time",
                              "updates are synchronous within a callback (no frame scheduling)"],
        "self_hosting": boot, "cross_stage": regress,
        "release": dict(release, reproducible_module=reproducible),
        "release_state": "evidence for an uncommitted tree" if rev.endswith("-dirty") else "evidence for commit " + rev,
        "gates": g3, "failed_gates": f3, "final_verdict": v3,
    })

    for stage, src_fp, nsrc, rep_path, verdict_, levels, extra in [
        ("37.2", src2, n2, "STAGE_37_2_VERIFICATION_REPORT.json", v2, lv2, {"abi_manifest": {"path": "STAGE_37_2_ABI_MANIFEST.json", "sha256": file_sha("STAGE_37_2_ABI_MANIFEST.json")}}),
        ("37.3", src3, n3, "STAGE_37_3_VERIFICATION_REPORT.json", v3, lv3, {"ui_runtime_fingerprint": ui_rt_fp, "ui_runtime_fingerprint_covers": ["std/ui.sal"]})]:
        manifest = dict({
            "stage": stage, "timestamp": NOW(), "git_revision": rev, "source_fingerprint": src_fp, "source_files": nsrc,
            "abi_fingerprint": abi_fp, "runtime_fingerprint": runtime_fp, "runtime_fingerprint_covers": RUNTIME_FILES,
            "compiler": {"stage3_c2_sha256": file_sha("target/bootstrap/salivoc_gen2" + EXE), "c2_equals_c3": boot.get("c2_equals_c3"),
                         "sf_sha256": file_sha("target/release/sf" + EXE)},
            "artifacts": [{"program": n, "opt": o, "digest": d} for o, l in levels.items() for n, d in l["digests"].items()],
            "report": {"path": rep_path, "sha256": file_sha(rep_path), "final_verdict": verdict_},
        }, **extra)
        with open(os.path.join(ROOT, f"STAGE_{stage.replace('.', '_')}_MANIFEST.json"), "w", encoding="utf-8", newline="\n") as fh:
            json.dump(manifest, fh, indent=2)
            fh.write("\n")
    shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    main()
