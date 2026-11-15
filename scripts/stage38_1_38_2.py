# SPDX-License-Identifier: FSL-1.1-Apache-2.0
"""Stage 38.1 (native desktop windowing / canvas) and Stage 38.2 (2D/3D game bindings) verification.

Builds the real test programs with sf + the self-hosted Stage 3 compiler at -O0..-O3, runs them on
the real desktop (OpenGL read-back checks), drives shown windows with real OS input and captures
them through the OS (scripts/desktop_e2e.py), builds/shows/closes every example, runs the
negative, naming, ABI and cross-stage checks, and writes two independent reports and manifests:
  STAGE_38_1_VERIFICATION_REPORT.json  STAGE_38_1_MANIFEST.json
  STAGE_38_2_VERIFICATION_REPORT.json  STAGE_38_2_MANIFEST.json
Usage: python scripts/stage38_1_38_2.py [--cargo]   (--cargo also runs cargo test -p salivo_cli)
Windows only: the desktop platform has no other backend.
"""
import glob, json, os, platform, re, shutil, subprocess, sys, tempfile, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import stage34_6_37_1 as s371  # shared helpers: run, sha, git_rev, fingerprint, gate, verdict, report
import desktop_e2e as d

ROOT, EXE, SF = s371.ROOT, s371.EXE, s371.SF
gate, verdict, fingerprint, file_sha, sha = s371.gate, s371.verdict, s371.fingerprint, s371.file_sha, s371.sha
NOW = lambda: time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
SALIVOC = os.environ.get("SALIVO_STAGE3_COMPILER") or os.path.join(os.path.expanduser("~"), ".salivo", "bin", "salivoc" + EXE)
ENV = dict(os.environ, SALIVO_STD_PATH=os.path.join(ROOT, "std"), SALIVO_STAGE3_COMPILER=SALIVOC,
           SALIVO_STAGE3_DIR=os.path.join(ROOT, "compiler", "stage3"))
OPTS = ["0", "1", "2", "3"]
BASE_REV = "7e9792c"  # last commit before Stage 38.1/38.2: its ABI rows must survive unchanged
ABI = "crates/salivo_backend/src/salivo_sys_abi.def"
RUNTIME = ["crates/salivo_backend/src/salivo_sys_runtime.c", "crates/salivo_backend/src/salivo_gfx_runtime.inc"]
COMMON = RUNTIME + [ABI, "crates/salivo_backend/src/linker.rs", "std/desktop.sal", "scripts/stage38_1_38_2.py",
                    "scripts/desktop_e2e.py", "docs/STAGE_38_1_DESKTOP.md"]
SOURCES_381 = COMMON + ["tests/stage38_1/*.sal", "examples/desktop/*.sal"]
SOURCES_382 = COMMON + ["std/game.sal", "docs/STAGE_38_2_GAME.md", "tests/stage38_2/*.sal", "tests/stage38_2/assets/*", "examples/game/*.sal"]
EXAMPLES = {
    "desktop/desktop_hello": "Hello, Salivo desktop", "desktop/desktop_events": "Salivo events (close to quit)",
    "desktop/desktop_input": "Salivo input: arrows, mouse, Esc", "desktop/desktop_canvas": "Salivo canvas",
    "desktop/desktop_resize": "Salivo resize (F = fullscreen)", "game/game_hello": "Salivo game",
    "game/game_2d": "Salivo 2D (+/- zoom)", "game/game_input": "Salivo input", "game/game_scene": "Salivo scene (click to spawn)",
    "game/game_3d": "Salivo 3D",
}
LIMITS_381 = ["Windows x86-64 only: Linux and macOS have no backend (every call returns -12); wasm32 cannot link the native runtime",
              "Borderless fullscreen only (no exclusive mode); IME composition UI not exposed (finished characters arrive as text events)",
              "Window frames pause while the user drags a border (Windows modal size loop)",
              "Sanitizers (ASan/UBSan/TSan) were not run on the runtime; leak evidence is process-heap measurement and live-object counters",
              "Verified on the single GPU/driver named in graphics_backend; other drivers untested"]
LIMITS_382 = ["Needs the Stage 3 compiler (Game/Scene are mutated through parameters)",
              "BMP (uncompressed 24/32-bit) is the only asset format; no audio, physics, animation, particles, PBR, index buffers or parent/child transforms",
              "OpenGL compatibility profile (GLSL 1.10/1.20 built-ins); -12 on drivers without OpenGL 1.5 buffers or 2.0 shaders",
              "Sanitizers were not run; leak evidence is process-heap measurement and live-object counters",
              "Verified on the single GPU/driver named in graphics_backend; other drivers untested"]


def build(src, work, opt="2", rust=False, target=None):
    """sf build of one source (and its assets/ directory) copied into work; returns (rc, artifact, log)."""
    os.makedirs(work, exist_ok=True)
    shutil.copy(src, work)
    assets = os.path.join(os.path.dirname(src), "assets")
    if os.path.isdir(assets) and not os.path.isdir(os.path.join(work, "assets")):
        shutil.copytree(assets, os.path.join(work, "assets"))
    cmd = [SF, "build", os.path.basename(src), "-O", opt] + (["--compiler", "rust"] if rust else []) + (["--target", target] if target else [])
    p = subprocess.run(cmd, cwd=work, capture_output=True, env=ENV, timeout=1800)
    stem = os.path.splitext(os.path.basename(src))[0]
    return p.returncode, os.path.join(work, "build", stem + (".wasm" if target else EXE)), (p.stdout + p.stderr).decode("utf-8", "replace")


def stage3_used(log):
    return "Stage 3 cannot compile" not in log


def checks(art, cwd):
    """Runs a PASS/FAIL test program; returns ({id: (ok, detail)}, done_line, exit code)."""
    p = subprocess.run([art], cwd=cwd, capture_output=True, timeout=900)
    out = p.stdout.decode("utf-8", "replace")
    res = {}
    for line in out.splitlines():
        m = re.match(r"(PASS|FAIL) (\S+) ?(.*)", line)
        if m:
            res[m.group(2)] = (m.group(1) == "PASS", m.group(3))
    done = next((l for l in out.splitlines() if l.startswith("DONE")), "")
    return res, done, p.returncode


def run_e2e(art, cwd, title, drive):
    """Launches a shown-window program, drives it with real OS input, returns (facts, log lines, exit)."""
    p = d.Proc(art, cwd)
    facts = {"ready": p.wait_line("READY", 30) is not None}
    h = d.find(title, 20)
    facts["window"] = bool(h)
    if h:
        time.sleep(0.6)
        facts["focused"] = d.focus(h)
        drive(h, facts)
    rc, lines = p.finish(20)
    return facts, lines, rc


def drive_381(h, f):
    w, ht, get = d.capture(h)
    f["capture_size"] = [w, ht]
    f["os_capture_initial"] = bool(get) and get(10, 10) == 0x0000FF and get(120, 60) == 0xFF0000
    d.tap(0x41)
    time.sleep(0.15)
    d.text("é")
    time.sleep(0.15)
    d.click(h, 200, 150)
    time.sleep(0.15)
    d.wheel(120)
    time.sleep(0.5)
    w, ht, get = d.capture(h)
    f["os_capture_after_input"] = bool(get) and get(210, 160) == 0x00FF00 and get(120, 60) == 0x0000FF
    d.alt_f4()


def drive_382(h, f):
    def sprite():
        _, _, get = d.capture(h)
        xs = [x for x in range(320) if get and get(x, 120) in (0xFF0000, 0xFFFF00)]
        return (min(xs), max(xs)) if xs else None
    f["sprite_initial"] = sprite()
    d._send(d.key(0x27))
    time.sleep(0.5)
    d._send(d.key(0x27, True))
    time.sleep(0.3)
    f["sprite_after_right"] = sprite()
    d.tap(0x20)
    time.sleep(0.3)
    _, _, get = d.capture(h)
    s = f["sprite_after_right"]
    f["color_after_space"] = get(s[0] + 5, 120) if (get and s) else None
    d.click(h, 250, 60)
    time.sleep(0.3)
    _, _, get = d.capture(h)
    f["pixel_at_click"] = get(250, 60) if get else None
    d.u32.ShowWindow(h, 6)  # minimize: real focus loss
    time.sleep(0.6)
    d.u32.ShowWindow(h, 9)
    d.focus(h)
    time.sleep(0.4)
    d.alt_f4()


def run_example(art, title):
    p = d.Proc(art, os.path.dirname(art))
    h = d.find(title, 20)
    res = {"window": bool(h)}
    if h:
        time.sleep(0.8)
        w, ht, get = d.capture(h)
        colors = {get(x, y) for x in range(0, w, max(1, w // 16)) for y in range(0, ht, max(1, ht // 16))} if get else set()
        res["rendered"] = len(colors) >= 2 or (len(colors) == 1 and 0 not in colors)
        res["colors"] = len(colors)
        d.u32.PostMessageW.argtypes = [d.W.HWND, d.W.UINT, d.W.WPARAM, d.W.LPARAM]
        d.u32.PostMessageW(h, 0x0010, 0, 0)  # WM_CLOSE through the OS queue
    rc, lines = p.finish(20)
    res["exit"] = rc
    res["ok"] = res.get("window") and res.get("rendered") and rc == 0
    return res


def prefixed(results, prefixes):
    """Gate over every check whose id starts with one of the prefixes, at every optimization level."""
    hits = {k: v for opt in results.values() for k, v in opt.items() if any(k == p or k.startswith(p + ".") for p in prefixes)}
    ok = bool(hits) and all(all(r[k][0] for k in r if any(k == p or k.startswith(p + ".") for p in prefixes)) for r in results.values())
    return gate(ok, {k: v[1] for k, v in sorted(hits.items())})


def public_names(path):
    return re.findall(r"^pub (?:func|const|struct) (\w+)", open(os.path.join(ROOT, path), encoding="utf-8").read(), re.M)


def fake_scan(paths):
    hits = []
    for rel in paths:
        for i, line in enumerate(open(os.path.join(ROOT, rel), encoding="utf-8"), 1):
            if re.search(r"\b(TODO|FIXME|stub|placeholder|mock|fake|dummy|unimplemented)\b", line, re.I):
                hits.append(f"{rel}:{i}")
    return hits


def c2_identity():
    toml = open(os.path.join(ROOT, "STAGE_3_MANIFEST.toml"), encoding="utf-8").read()
    m = re.search(r"\[freeze_evidence\.x86_64-pc-windows-msvc\]\s*c2_sha256 = \"([0-9A-F]+)\"", toml)
    have = sha(open(SALIVOC, "rb").read()).upper() if os.path.isfile(SALIVOC) else None
    return {"compiler": SALIVOC, "sha256": have, "manifest_c2_sha256": m.group(1) if m else None, "frozen_c2": bool(m) and have == m.group(1)}


def manifest(path, stage, sources, fp):
    files = sorted({os.path.relpath(p, ROOT).replace(os.sep, "/") for g in sources for p in glob.glob(os.path.join(ROOT, g)) if os.path.isfile(p)})
    body = {"stage": stage, "generated": NOW(), "source_revision": s371.git_rev(), "source_fingerprint": fp,
            "files": {f: file_sha(f) for f in files}}
    with open(os.path.join(ROOT, path), "w", encoding="utf-8", newline="\n") as fh:
        json.dump(body, fh, indent=2)
        fh.write("\n")


def main():
    if os.name != "nt":
        sys.exit("Stage 38.1/38.2 verification needs Windows (the only desktop backend)")
    cargo = "--cargo" in sys.argv
    obj = os.path.join(ROOT, "target", "stage3_sys_runtime.o")
    if os.path.exists(obj):
        os.remove(obj)  # Stage 3 links a runtime object built from the current sources
    work = tempfile.mkdtemp(prefix="stage38_")
    c2 = c2_identity()
    t381, t382 = os.path.join(ROOT, "tests", "stage38_1"), os.path.join(ROOT, "tests", "stage38_2")

    # core suites at every optimization level, Stage 3
    core, logs, arts = {"381": {}, "382": {}}, {}, {}
    for key, src in (("381", os.path.join(t381, "desktop_core.sal")), ("382", os.path.join(t382, "game_core.sal"))):
        for opt in OPTS:
            wd = os.path.join(work, f"core{key}_O{opt}")
            rc, art, log = build(src, wd, opt)
            logs[f"{key}_O{opt}"] = {"build_exit": rc, "stage3": stage3_used(log)}
            if rc == 0 and stage3_used(log):
                res, done, prc = checks(art, wd)
                core[key][opt] = res
                logs[f"{key}_O{opt}"].update(done=done, exit=prc)
                if opt == "2":
                    arts[f"{key}_core"] = art
            else:
                core[key][opt] = {"build": (False, log[-800:])}
    # 38.1 core through the Rust pipeline too (second, independent code generator)
    rc, art, log = build(os.path.join(t381, "desktop_core.sal"), os.path.join(work, "core381_rust"), "2", rust=True)
    rust381 = checks(art, os.path.dirname(os.path.dirname(art))) if rc == 0 else ({}, "", rc)

    # real desktop E2E at -O0 and -O3
    e2e = {"381": {}, "382": {}}
    for opt in ("0", "3"):
        for key, src, title, drive in (("381", os.path.join(t381, "desktop_e2e.sal"), "salivo-e2e-381", drive_381),
                                       ("382", os.path.join(t382, "game_e2e.sal"), "salivo-e2e-382", drive_382)):
            wd = os.path.join(work, f"e2e{key}_O{opt}")
            rc, art, log = build(src, wd, opt)
            if rc == 0 and stage3_used(log):
                facts, lines, prc = run_e2e(art, wd, title, drive)
                e2e[key][opt] = {"facts": facts, "lines": lines, "exit": prc}
                if opt == "3":
                    arts[f"{key}_e2e"] = art
            else:
                e2e[key][opt] = {"facts": {}, "lines": [log[-800:]], "exit": rc}

    # examples
    ex = {}
    for name, title in EXAMPLES.items():
        rc, art, log = build(os.path.join(ROOT, "examples", name + ".sal"), os.path.join(work, "ex_" + name.replace("/", "_")), "2")
        ex[name] = run_example(art, title) if rc == 0 and stage3_used(log) else {"ok": False, "build": log[-600:]}

    # coexistence with the browser target and other regressions
    wasm_desktop = build(os.path.join(ROOT, "examples", "desktop", "desktop_hello.sal"), os.path.join(work, "wasm_desktop"), "2", target="wasm32")
    browser_src = os.path.join(ROOT, "examples", "browser", "hello_browser.sal")
    wasm_browser = build(browser_src, os.path.join(work, "wasm_browser"), "2", target="wasm32") if os.path.isfile(browser_src) else (1, "", "missing")
    regress = {}
    for name, src in (("stage38_sys_smoke", "tests/stage38/sys_smoke.sal"),):  # tests/stdlib/sys_test.sal needs argv: covered by cargo test
        rc, art, log = build(os.path.join(ROOT, src), os.path.join(work, "reg_" + name), "2")
        p = subprocess.run([art], cwd=os.path.dirname(art), capture_output=True, timeout=600) if rc == 0 else None
        prc = p.returncode if p else rc
        regress[name] = {"build": rc, "stage3": stage3_used(log), "exit": prc}
        if prc:  # keep the failing check's message as evidence
            regress[name]["output"] = (p.stdout + p.stderr).decode("utf-8", "replace")[-600:] if p else log[-600:]
    rc, out, err = s371.run(["cargo", "test", "-p", "salivo_common", "--release"], timeout=1800)
    regress["salivo_common_abi"] = {"exit": rc, "summary": re.findall(r"test result: .*", out)[-1:] }
    if cargo:
        # debug profile (some tests run target/debug/sf); the full suite takes longer than run()'s default timeout
        p = subprocess.run(["cargo", "test", "-p", "salivo_cli", "--no-fail-fast"], cwd=ROOT, capture_output=True, timeout=7200)
        out = p.stdout.decode("utf-8", "replace") + p.stderr.decode("utf-8", "replace")
        regress["salivo_cli"] = {"exit": p.returncode, "passed": sum(int(m) for m in re.findall(r"test result: \w+\. (\d+) passed", out)),
                                 "failed": sum(int(m) for m in re.findall(r"(\d+) failed", out)),
                                 "failing_tests": re.findall(r"^test (\S+) \.\.\. FAILED", out, re.M)}

    # static audits
    old_rows = [l for l in subprocess.run(["git", "show", f"{BASE_REV}:{ABI}"], cwd=ROOT, capture_output=True, text=True).stdout.splitlines()
                if l and not l.startswith(("#", "@"))]
    abi_now = open(os.path.join(ROOT, ABI), encoding="utf-8").read()
    gfx_rows = [l for l in abi_now.splitlines() if re.match(r"rtsys(win|ev|key|mouse|frame|timeus|cam|tex|draw|mesh|shader|gfx)", l)]
    abi = {"abi_version": re.search(r"@abi_version (\d+)", abi_now).group(1), "rows_added": len(gfx_rows),
           "base_rows_unchanged": all(r in abi_now.splitlines() for r in old_rows), "base_rows": len(old_rows)}
    names381, names382 = public_names("std/desktop.sal"), public_names("std/game.sal")
    bad_names = [n for n in names381 + names382 if "_" in n or re.match(r"(win32|x11|gl|vk|d3d|mtl)[A-Z_]", n)]
    fakes = fake_scan(RUNTIME[1:] + ["std/desktop.sal", "std/game.sal"])
    renderer = core["381"].get("2", {}).get("D19.backend", (False, ""))[1]
    rev = s371.git_rev()

    def e2e_ok(key, pred):
        return all(pred(e2e[key][o]) for o in e2e[key]) and len(e2e[key]) == 2

    def has(lines, prefix):
        return any(l.startswith(prefix) for l in lines)

    def docs_ok(doc, names):
        text = open(os.path.join(ROOT, doc), encoding="utf-8").read()
        missing = [n for n in names if n not in text and not n.startswith(("Event", "Key"))]
        return gate(not missing, {"missing_from_doc": missing})

    def same_across_opts(key):
        sets = {o: sorted(k for k, v in r.items() if v[0]) for o, r in core[key].items()}
        vals = list(sets.values())
        return gate(len(vals) == 4 and all(v == vals[0] for v in vals) and all(all(v[0] for v in r.values()) for r in core[key].values()),
                    {o: f"{len(s)} passing checks" for o, s in sets.items()} | {"stage3": {k: v["stage3"] for k, v in logs.items() if k.startswith(key)}})

    # ---------------- 38.1 gates
    c1 = core["381"]
    g1 = {
        "D1_source_inventory": gate(all(os.path.isfile(os.path.join(ROOT, f)) for f in COMMON), COMMON),
        "D2_platform_inventory": gate(platform.system() == "Windows" and platform.machine().lower() in ("amd64", "x86_64"),
                                      {"os": platform.platform(), "machine": platform.machine(), "target": "x86_64-pc-windows-msvc"}),
        "D3_native_abi_inventory": gate(abi["base_rows_unchanged"] and abi["rows_added"] >= 30 and abi["abi_version"] == "38100", abi),
        "D4_window_creation": prefixed(c1, ["D4"]),
        "D5_window_destruction": prefixed(c1, ["D27.destroy", "D31.objects"]),
        "D6_invalid_creation": prefixed(c1, ["D6"]),
        "D7_state_machine": prefixed(c1, ["D7", "D23.beginTwice", "D10.resizeBlocked"]),
        "D8_resize": prefixed(c1, ["D8"]),
        "D9_position": prefixed(c1, ["D9"]),
        "D10_fullscreen": prefixed(c1, ["D10"]),
        "D11_focus": gate(e2e_ok("381", lambda r: has(r["lines"], "EV focus true")), "focus events from the OS"),
        "D12_close_events": gate(e2e_ok("381", lambda r: has(r["lines"], "EV close")), "Alt+F4 reaches the program as EventClose"),
        "D13_event_loop": gate(e2e_ok("381", lambda r: r["facts"].get("ready") and has(r["lines"], "EV wheel 120")), "one loop delivers window, key, text, mouse and wheel events"),
        "D14_event_ordering": gate(e2e_ok("381", lambda r: [l for l in r["lines"] if l.startswith(("EV keydown 65", "EV text 97", "EV keyup 65"))] == ["EV keydown 65 scan 30", "EV text 97", "EV keyup 65 held false"]),
                                   "key down, then its text, then key up"),
        "D15_event_reentrancy_thread_affinity": prefixed(c1, ["D15"]),
        "D16_keyboard": gate(e2e_ok("381", lambda r: has(r["lines"], "EV keydown 65 scan 30") and has(r["lines"], "EV text 233")), "physical key (scan code), logical key (VK) and Unicode text"),
        "D17_mouse": gate(e2e_ok("381", lambda r: has(r["lines"], "EV mousedown 1 200 150") and has(r["lines"], "EV mouseup 1")), "click at client (200,150)"),
        "D18_input_cleanup": gate(e2e_ok("381", lambda r: has(r["lines"], "EV keyup 18 held false")), "key state released"),
        "D19_graphics_context": prefixed(c1, ["D19"]),
        "D20_render_surface": prefixed(c1, ["D21"]),
        "D21_framebuffer_canvas": prefixed(c1, ["D29"]),
        "D22_resize_render_integration": prefixed(c1, ["D22", "D8.rapid"]),
        "D23_frame_lifecycle": prefixed(c1, ["D23"]),
        "D24_presentation": prefixed(c1, ["D24", "D27.vsync"]),
        "D25_resource_ownership": prefixed(c1, ["D26.reuse", "D15.purge"]),
        "D26_stale_handles": prefixed(c1, ["D26"]),
        "D27_double_destruction": prefixed(c1, ["D27"]),
        "D28_repeated_create_destroy": prefixed(c1, ["D28"]),
        "D29_rendering_output": gate(prefixed(c1, ["D29"])["pass"] and e2e_ok("381", lambda r: r["facts"].get("os_capture_initial") and r["facts"].get("os_capture_after_input")),
                                     "GPU read-back plus OS-compositor capture (PrintWindow) before and after input"),
        "D30_performance_sanity": prefixed(c1, ["D30"]),
        "D31_resource_leaks": prefixed(c1, ["D31"]),
        "D32_shutdown": gate(e2e_ok("381", lambda r: has(r["lines"], "SHUTDOWN 0 live 0") and r["exit"] == 0), "close event, destroy, zero live windows, exit 0"),
        "D33_platform_specific": gate(wasm_desktop[0] != 0 and wasm_browser[0] == 0,
                                      {"desktop_program_wasm32_build_exit": wasm_desktop[0], "browser_example_wasm32_build_exit": wasm_browser[0]}),
        "D34_optimization": same_across_opts("381"),
        "D34_rust_pipeline": gate(rust381[2] == 0 and rust381[0] and all(v[0] for v in rust381[0].values()), rust381[1]),
        "D35_documentation": docs_ok("docs/STAGE_38_1_DESKTOP.md", names381),
        "D35_naming_and_stub_audit": gate(not bad_names and not fakes, {"bad_names": bad_names, "suspicious_words": fakes}),
        "D36_fingerprints": gate(True, {}),
        "D37_artifacts": gate(all(os.path.isfile(arts.get(k, "")) for k in ("381_core", "381_e2e")), {}),
        "D37_examples": gate(all(ex[n]["ok"] for n in ex if n.startswith("desktop/")), {n: ex[n] for n in ex if n.startswith("desktop/")}),
        "D38_release": gate(not rev.endswith("-dirty") and c2["frozen_c2"], {"source_revision": rev, "stage3_compiler": c2}),
    }
    # ---------------- 38.2 gates
    c2r = core["382"]
    e = e2e["382"]

    def moved(r):
        a, b = r["facts"].get("sprite_initial"), r["facts"].get("sprite_after_right")
        return bool(a and b) and 100 <= b[0] - a[0] <= 220
    g2 = {
        "G1_source_inventory": gate(all(os.path.isfile(os.path.join(ROOT, f)) for f in ["std/game.sal", "docs/STAGE_38_2_GAME.md"]), ["std/game.sal"]),
        "G2_engine_api_inventory": gate(len(names382) >= 50, {"public": names382}),
        "G3_game_loop": prefixed(c2r, ["G3"]),
        "G4_delta_time": prefixed(c2r, ["G4"]),
        "G5_update_render_order": gate(e2e_ok("382", moved), "input polled by gameFrame moves the sprite before the frame that shows it"),
        "G6_input_integration": gate(prefixed(c2r, ["G6"])["pass"] and e2e_ok("382", lambda r: has(r["lines"], "COLOR toggled") and has(r["lines"], "CLICK 250 60")),
                                     "held key, single-frame tap and click from real OS input"),
        "G7_2d_primitives": prefixed(c2r, ["G7"]),
        "G8_2d_transforms": prefixed(c2r, ["G8"]),
        "G9_2d_camera": prefixed(c2r, ["G9"]),
        "G10_textures": prefixed(c2r, ["G10"]),
        "G11_render_resource_lifecycle": prefixed(c2r, ["G10.destroy", "G21.staleTex", "G20.ownerGone"]),
        "G12_3d_transforms": prefixed(c2r, ["G12"]),
        "G13_3d_camera": prefixed(c2r, ["G13"]),
        "G14_mesh": prefixed(c2r, ["G14"]),
        "G15_material": prefixed(c2r, ["G15"]),
        "G16_shader": prefixed(c2r, ["G16"]),
        "G17_gpu_draw_path": prefixed(c2r, ["G17"]),
        "G18_scene_entity": prefixed(c2r, ["G18"]),
        "G19_entity_lifetime": prefixed(c2r, ["G19"]),
        "G20_resource_destruction": prefixed(c2r, ["G20"]),
        "G21_stale_handles": prefixed(c2r, ["G21"]),
        "G22_window_close_integration": gate(prefixed(c2r, ["G22"])["pass"] and e2e_ok("382", lambda r: has(r["lines"], "SHUTDOWN 0 windows 0 textures 0") and r["exit"] == 0),
                                             "Alt+F4 ends gameFrame, shutdown releases everything, exit 0"),
        "G23_pause_focus": gate(e2e_ok("382", lambda r: has(r["lines"], "PAUSED true") and has(r["lines"], "PAUSED false")), "minimize pauses, restore resumes"),
        "G24_repeated_load_unload": prefixed(c2r, ["G24"]),
        "G25_memory_stability": prefixed(c2r, ["G25"]),
        "G26_real_rendered_output": gate(e2e_ok("382", lambda r: moved(r) and r["facts"].get("color_after_space") == 0xFFFF00 and r["facts"].get("pixel_at_click") == 0xFFFF00),
                                         {o: e[o]["facts"] for o in e}),
        "G27_stress": prefixed(c2r, ["G27"]),
        "G28_error_paths": prefixed(c2r, ["G28"]),
        "G29_optimization": same_across_opts("382"),
        "G30_cross_stage_regression": gate(all(r.get("exit") == 0 and r.get("stage3", True) for k, r in regress.items() if k != "salivo_cli")
                                           and (not cargo or regress["salivo_cli"]["failed"] == 0)
                                           and all(v[0] for r in c1.values() for v in r.values()) and wasm_browser[0] == 0, regress),
        "G31_fingerprints": gate(True, {}),
        "G32_artifacts": gate(all(os.path.isfile(arts.get(k, "")) for k in ("382_core", "382_e2e")) and all(ex[n]["ok"] for n in ex if n.startswith("game/")),
                              {n: ex[n] for n in ex if n.startswith("game/")}),
        "G33_release": gate(not rev.endswith("-dirty") and c2["frozen_c2"], {"source_revision": rev, "stage3_compiler": c2}),
        "G35_naming_and_stub_audit": g1["D35_naming_and_stub_audit"],
        "G35_documentation": docs_ok("docs/STAGE_38_2_GAME.md", names382),
    }

    for stage, gates, sources, keys, limits in (("38.1", g1, SOURCES_381, ("381_core", "381_e2e"), LIMITS_381),
                                                ("38.2", g2, SOURCES_382, ("382_core", "382_e2e"), LIMITS_382)):
        fp, nfiles = fingerprint(sources)
        tag = stage.replace(".", "_")
        gates[[k for k in gates if "fingerprints" in k][0]] = gate(True, {"source_fingerprint": fp, "files": nfiles})
        result, failed = verdict(gates)
        tests = [v for r in core["381" if stage == "38.1" else "382"].values() for v in r.values()]
        manifest(f"STAGE_{tag}_MANIFEST.json", stage, sources, fp)
        s371.report(f"STAGE_{tag}_VERIFICATION_REPORT.json", {
            "stage": stage, "version": json.load(open(os.path.join(ROOT, "editors", "vscode", "package.json")))["version"],
            "source_revision": rev, "timestamp": NOW(), "target_platform": "x86_64-pc-windows-msvc (" + platform.platform() + ")",
            "platform_backend": "Win32 (user32/gdi32), per-monitor DPI aware", "graphics_backend": "OpenGL via WGL: " + renderer,
            "compiler_fingerprint": c2, "runtime_fingerprint": fingerprint(RUNTIME)[0], "abi_fingerprint": file_sha(ABI),
            "source_fingerprint": fp, "test_count": len(tests), "pass_count": sum(1 for t in tests if t[0]),
            "failure_count": sum(1 for t in tests if not t[0]), "gate_count": len(gates),
            "optimization_levels": OPTS, "e2e": e2e["381" if stage == "38.1" else "382"],
            "artifact_hashes": {k: sha(open(arts[k], "rb").read()) for k in keys if k in arts},
            "sanitizers": "not run", "known_limitations": limits,
            "release_state": "COMMITTED" if not rev.endswith("-dirty") else "UNCOMMITTED SOURCES (commit and re-run before citing)",
            "gates": gates, "failed_gates": failed, "final_verdict": result,
        })
    shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    main()
