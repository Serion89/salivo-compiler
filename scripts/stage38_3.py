# SPDX-License-Identifier: FSL-1.1-Apache-2.0
"""Stage 38.3 (engine layer: images, sprite sheets, animation, fonts, audio, 2D physics, tile maps,
immediate-mode GUI, platformer example) verification.

Builds tests/stage38_3/engine_core.sal with sf + the self-hosted Stage 3 compiler at -O0..-O3 and
runs it on the real desktop (OpenGL read-back, OS audio mixer), drives the platformer example with
real OS input and captures it through the OS (scripts/desktop_e2e.py), re-runs the 38.1 and 38.2
core suites against the changed runtime, audits ABI stability, naming, documentation and stubs, and
writes STAGE_38_3_VERIFICATION_REPORT.json and STAGE_38_3_MANIFEST.json.
Assets come from scripts/gen_engine_assets.py (committed; re-run it to rebuild them).
Usage: python scripts/stage38_3.py      Windows only: the desktop platform has no other backend.
"""
import json, os, platform, re, shutil, subprocess, sys, tempfile, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import stage34_6_37_1 as s371
import stage38_1_38_2 as s38
import desktop_e2e as d

ROOT, gate, verdict, fingerprint, file_sha, sha = s371.ROOT, s371.gate, s371.verdict, s371.fingerprint, s371.file_sha, s371.sha
build, checks, public_names, fake_scan, prefixed = s38.build, s38.checks, s38.public_names, s38.fake_scan, s38.prefixed
OPTS = s38.OPTS
BASE_REV = "7077c22"  # Release 1.0.17, the last commit before Stage 38.3: its ABI signatures must survive
ABI = s38.ABI
RUNTIME = s38.RUNTIME
MODULES = ["std/audio.sal", "std/physics2d.sal", "std/tilemap.sal", "std/gui.sal"]
GAME_NEW = ["cameraScreen", "drawRegion", "SpriteAnim", "animNew", "animPlay", "animReset", "animUpdate", "animCell",
            "animFrame", "animDone", "drawAnim", "fontLoad", "drawText", "textWidth", "textHeight"]
SOURCES = RUNTIME + [ABI, "std/game.sal", "std/desktop.sal"] + MODULES + [
    "tests/stage38_3/*.sal", "tests/stage38_3/assets/*", "examples/game/game_platformer.sal", "examples/game/assets/*",
    "scripts/stage38_3.py", "scripts/gen_engine_assets.py", "docs/STAGE_38_3_ENGINE.md"]
LIMITS = ["Windows x86-64 only (GDI+, GDI, MCI, OpenGL through WGL); every call returns -12 elsewhere",
          "Fonts rasterize code points 32..255 (Latin-1); other characters draw as '?'; no kerning, no shaping",
          "Audio through MCI: tens of milliseconds of latency, one playing instance per loaded sound; MP3 decoding relies on the OS codec (tests use WAV)",
          "Physics: axis-aligned boxes and circles, equal masses, no rotation, no joints, O(n^2) body pairs, no swept body-body tests (the tile grid is swept)",
          "Tile maps: one layer, every non-zero tile solid; camera culling assumes an unrotated camera",
          "Sanitizers were not run; leak evidence is live-object counters and create/destroy cycles",
          "Verified on the single GPU/driver and audio device of the test machine"]
SHIRT = 0xDC3C3C  # hero shirt color in examples/game/assets/hero.png


def hero_box(h):
    """Bounding box (x0, y0, x1, y1) of the hero's shirt pixels in an OS capture of the window."""
    w, ht, get = d.capture(h)
    if not get:
        return None
    pts = [(x, y) for y in range(0, ht, 2) for x in range(0, w, 2) if get(x, y) == SHIRT]
    if not pts:
        return None
    xs, ys = [p[0] for p in pts], [p[1] for p in pts]
    return min(xs), min(ys), max(xs), max(ys)


GRASS = 0x5ABE46  # top rows of the ground tile in examples/game/assets/tiles.png


def drive_platformer(art, cwd):
    """Real OS input: Right moves the hero, Space makes it jump, Esc quits with exit 0."""
    p = d.Proc(art, cwd)
    h = d.find("Salivo platformer", 20)
    f = {"window": bool(h)}
    if h:
        time.sleep(1.0)
        f["focused"] = d.focus(h)
        time.sleep(0.3)
        w, ht, get = d.capture(h)
        f["tiles_rendered"] = bool(get) and any(get(x, y) == GRASS for y in range(0, ht, 2) for x in range(0, w, 2))
        f["hero_start"] = hero_box(h)
        d._send(d.key(0x27))
        time.sleep(0.35)
        d._send(d.key(0x27, True))
        time.sleep(0.3)
        f["hero_after_right"] = hero_box(h)
        d._send(d.key(0x20))
        time.sleep(0.15)
        f["hero_in_jump"] = hero_box(h)
        d._send(d.key(0x20, True))
        time.sleep(1.0)
        f["hero_landed"] = hero_box(h)
        d.tap(0x1B)
    rc, lines = p.finish(20)
    f["exit"] = rc
    a, b, c, e = f.get("hero_start"), f.get("hero_after_right"), f.get("hero_in_jump"), f.get("hero_landed")
    f["moved_right"] = bool(a and b) and 30 <= b[0] - a[0] <= 120 and abs(b[1] - a[1]) <= 2
    f["jumped"] = bool(b and c) and b[1] - c[1] >= 20
    f["landed_again"] = bool(b and e) and abs(e[1] - b[1]) <= 2
    f["ok"] = f["window"] and f.get("tiles_rendered") and f["moved_right"] and f["jumped"] and f["landed_again"] and rc == 0
    return f


def close_run(art, cwd):
    """The example as a user meets it: shown, rendering its assets, closed by the window's close box."""
    p = d.Proc(art, cwd)
    h = d.find("Salivo platformer", 20)
    res = {"window": bool(h)}
    if h:
        time.sleep(1.0)
        w, ht, get = d.capture(h)
        res["tiles_rendered"] = bool(get) and any(get(x, y) == GRASS for y in range(0, ht, 2) for x in range(0, w, 2))
        res["hero_rendered"] = hero_box(h) is not None
        d.u32.PostMessageW.argtypes = [d.W.HWND, d.W.UINT, d.W.WPARAM, d.W.LPARAM]
        d.u32.PostMessageW(h, 0x0010, 0, 0)  # WM_CLOSE through the OS queue
    rc, lines = p.finish(20)
    res["exit"] = rc
    res["ok"] = res["window"] and res.get("tiles_rendered") and res.get("hero_rendered") and rc == 0
    return res


def main():
    if os.name != "nt":
        sys.exit("Stage 38.3 verification needs Windows (the only desktop backend)")
    obj = os.path.join(ROOT, "target", "stage3_sys_runtime.o")
    if os.path.exists(obj):
        os.remove(obj)  # Stage 3 links a runtime object built from the current sources
    work = tempfile.mkdtemp(prefix="stage38_3_")
    c2 = s38.c2_identity()
    src = os.path.join(ROOT, "tests", "stage38_3", "engine_core.sal")

    core, logs, arts = {}, {}, {}
    for opt in OPTS:
        wd = os.path.join(work, f"core_O{opt}")
        rc, art, log = build(src, wd, opt)
        logs[f"O{opt}"] = {"build_exit": rc, "stage3": s38.stage3_used(log)}
        if rc == 0 and s38.stage3_used(log):
            res, done, prc = checks(art, wd)
            core[opt] = res
            logs[f"O{opt}"].update(done=done, exit=prc)
            if opt == "2":
                arts["core"] = art
        else:
            core[opt] = {"build": (False, log[-800:])}

    # the platformer: real input at -O3, plus the example run (show, render, close) at -O2
    # (run from the folder holding assets/, as `sf run` from examples/game would)
    wd = os.path.join(work, "e2e")
    rc, art, log = build(os.path.join(ROOT, "examples", "game", "game_platformer.sal"), wd, "3")
    e2e = drive_platformer(art, wd) if rc == 0 and s38.stage3_used(log) else {"ok": False, "build": log[-800:]}
    if rc == 0:
        arts["platformer"] = art
    wd = os.path.join(work, "example")
    rc, art, log = build(os.path.join(ROOT, "examples", "game", "game_platformer.sal"), wd, "2")
    example = close_run(art, wd) if rc == 0 and s38.stage3_used(log) else {"ok": False, "build": log[-600:]}

    # cross-stage: the 38.1 and 38.2 core suites against the changed runtime and game layer
    regress = {}
    for key, rel in (("38.1_desktop_core", "tests/stage38_1/desktop_core.sal"), ("38.2_game_core", "tests/stage38_2/game_core.sal")):
        wd = os.path.join(work, "reg_" + key)
        rc, art, log = build(os.path.join(ROOT, rel), wd, "2")
        if rc == 0 and s38.stage3_used(log):
            res, done, prc = checks(art, wd)
            regress[key] = {"exit": prc, "done": done, "failed": [k for k, v in res.items() if not v[0]], "count": len(res)}
        else:
            regress[key] = {"exit": rc, "build": log[-600:]}
    rc, out, err = s371.run(["cargo", "test", "-p", "salivo_common", "--release"], timeout=1800)
    regress["salivo_common_abi"] = {"exit": rc, "summary": re.findall(r"test result: .*", out)[-1:]}

    # static audits
    def sig(line):
        return "|".join(line.split("|")[:4])
    old_rows = [l for l in subprocess.run(["git", "show", f"{BASE_REV}:{ABI}"], cwd=ROOT, capture_output=True, text=True).stdout.splitlines()
                if l and not l.startswith(("#", "@"))]
    now_rows = [l for l in open(os.path.join(ROOT, ABI), encoding="utf-8").read().splitlines() if l and not l.startswith(("#", "@"))]
    new_rows = [l.split("|")[0] for l in now_rows if l.split("|")[0] not in {o.split("|")[0] for o in old_rows}]
    abi = {"base_rows": len(old_rows), "base_signatures_unchanged": {sig(o) for o in old_rows} <= {sig(n) for n in now_rows},
           "rows_added": new_rows, "abi_version": re.search(r"@abi_version (\d+)", open(os.path.join(ROOT, ABI), encoding="utf-8").read()).group(1)}
    names = [n for m in MODULES for n in public_names(m)] + GAME_NEW
    missing_game = [n for n in GAME_NEW if n not in public_names("std/game.sal")]
    bad_names = [n for n in names if "_" in n]
    doc = open(os.path.join(ROOT, "docs", "STAGE_38_3_ENGINE.md"), encoding="utf-8").read()
    undocumented = [n for n in names if n not in doc]
    fakes = fake_scan(MODULES + ["examples/game/game_platformer.sal"])
    rev = s371.git_rev()
    c = core

    gates = {
        "E1_source_inventory": gate(all(os.path.isfile(os.path.join(ROOT, f)) for f in MODULES + ["std/game.sal", "docs/STAGE_38_3_ENGINE.md"]) and not missing_game,
                                    {"modules": MODULES, "missing_game_functions": missing_game}),
        "E2_platform": gate(platform.system() == "Windows" and platform.machine().lower() in ("amd64", "x86_64"), {"os": platform.platform()}),
        "E3_abi_stability": gate(abi["base_signatures_unchanged"] and len(abi["rows_added"]) == 11 and abi["abi_version"] == "38100", abi),
        "E4_image_formats": prefixed(c, ["E1", "E2"]),
        "E5_sprite_regions": prefixed(c, ["E3"]),
        "E6_screen_space": prefixed(c, ["E4"]),
        "E7_fonts_text": prefixed(c, ["E5"]),
        "E8_animation": prefixed(c, ["E6"]),
        "E9_gui": prefixed(c, ["E7"]),
        "E10_audio": prefixed(c, ["E8"]),
        "E11_physics_motion": prefixed(c, ["E10", "E11", "E12", "E13", "E14"]),
        "E12_physics_queries": prefixed(c, ["E15", "E16"]),
        "E13_tile_grid_collision": prefixed(c, ["E17", "E20.attach", "E20.collide"]),
        "E14_physics_handles_and_errors": prefixed(c, ["E18"]),
        "E15_platformer_simulation": prefixed(c, ["E19"]),
        "E16_tilemaps": prefixed(c, ["E20"]),
        "E17_resource_lifetime": prefixed(c, ["E21", "E5.cycles", "E8.cycles", "E8.destroy"]),
        "E18_optimization_levels": gate(len(c) == 4 and all("build" not in r and r and all(v[0] for v in r.values()) for r in c.values())
                                        and len({tuple(sorted(r)) for r in c.values()}) == 1,
                                        {o: logs[f"O{o}"] for o in OPTS}),
        "E19_real_input_e2e": gate(e2e.get("ok"), e2e),
        "E20_example": gate(example.get("ok"), example),
        "E21_cross_stage_regression": gate(all(r.get("exit") == 0 and not r.get("failed") for r in regress.values()), regress),
        "E22_naming": gate(not bad_names, {"bad_names": bad_names, "public": names}),
        "E23_documentation": gate(not undocumented, {"missing_from_doc": undocumented}),
        "E24_stub_audit": gate(not fakes, {"suspicious_words": fakes}),
        "E25_fingerprints": gate(True, {}),
        "E26_release": gate(not rev.endswith("-dirty") and c2["frozen_c2"], {"source_revision": rev, "stage3_compiler": c2}),
    }
    fp, nfiles = fingerprint(SOURCES)
    gates["E25_fingerprints"] = gate(True, {"source_fingerprint": fp, "files": nfiles})
    result, failed = verdict(gates)
    tests = [v for r in c.values() for v in r.values()]
    renderer = subprocess.run(["powershell", "-NoProfile", "-Command", "(Get-CimInstance Win32_VideoController | Select-Object -First 1).Name"],
                              capture_output=True, text=True).stdout.strip()
    s38.manifest("STAGE_38_3_MANIFEST.json", "38.3", SOURCES, fp)
    s371.report("STAGE_38_3_VERIFICATION_REPORT.json", {
        "stage": "38.3", "version": json.load(open(os.path.join(ROOT, "editors", "vscode", "package.json")))["version"],
        "source_revision": rev, "timestamp": s38.NOW(), "target_platform": "x86_64-pc-windows-msvc (" + platform.platform() + ")",
        "backends": {"images": "GDI+ (PNG, JPEG, GIF, TIFF) and the built-in BMP reader", "fonts": "GDI glyph atlas in an OpenGL texture",
                     "audio": "winmm MCI (DirectShow decoders)", "graphics": "OpenGL via WGL: " + renderer},
        "compiler_fingerprint": c2, "runtime_fingerprint": fingerprint(RUNTIME)[0], "abi_fingerprint": file_sha(ABI),
        "source_fingerprint": fp, "test_count": len(tests), "pass_count": sum(1 for t in tests if t[0]),
        "failure_count": sum(1 for t in tests if not t[0]), "gate_count": len(gates), "optimization_levels": OPTS,
        "e2e": e2e, "artifact_hashes": {k: sha(open(v, "rb").read()) for k, v in arts.items() if os.path.isfile(v)},
        "sanitizers": "not run", "known_limitations": LIMITS,
        "release_state": "COMMITTED" if not rev.endswith("-dirty") else "UNCOMMITTED SOURCES (commit and re-run before citing)",
        "gates": gates, "failed_gates": failed, "final_verdict": result,
    })
    shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    main()
