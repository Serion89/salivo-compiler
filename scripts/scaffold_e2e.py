# SPDX-License-Identifier: FSL-1.1-Apache-2.0
"""End-to-end check of the `spm new` project templates, with the toolchain in target/release.

  fullstack  scaffold; build the frontend (sf build . --target wasm32); run the backend (spm run);
             fetch the page, the API, the wasm module and the browser bridge; refuse a path outside
             the frontend; render the page in headless Chrome/Edge and find the backend's greeting
  web        scaffold; spm run; GET /api/health and /api/hello
  game       scaffold; spm build (a window needs a desktop session, so it is not run)

Usage: python scripts/scaffold_e2e.py      prints one PASS/FAIL line per check, exits 1 on a failure
"""
import os, shutil, subprocess, sys, tempfile, time, urllib.error, urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
EXE = ".exe" if os.name == "nt" else ""
SPM = os.path.join(ROOT, "target", "release", "spm" + EXE)
SF = os.path.join(ROOT, "target", "release", "sf" + EXE)
BROWSERS = [r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
            "/usr/bin/google-chrome", "/usr/bin/chromium"]
results = []


def check(name, ok, detail=""):
    results.append(ok)
    print(("PASS" if ok else "FAIL"), name, detail)


def run(cmd, cwd):
    p = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, timeout=1800)
    return p.returncode, p.stdout + p.stderr


def get(port, path):
    with urllib.request.urlopen(f"http://127.0.0.1:{port}{path}", timeout=5) as r:
        return r.status, r.headers.get("content-type", ""), r.read()


def serve(cwd, port):
    """spm run with PORT; returns the process once /api/health answers (or None)."""
    p = subprocess.Popen([SPM, "run"], cwd=cwd, env=dict(os.environ, PORT=str(port)),
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    for _ in range(900):
        try:
            get(port, "/api/health")
            return p
        except Exception:
            if p.poll() is not None:
                break
            time.sleep(0.2)
    stop(p)
    return None


def stop(p):
    if os.name == "nt":
        subprocess.run(["taskkill", "/T", "/F", "/PID", str(p.pid)], capture_output=True)  # spm, sf run, the server
    else:
        p.kill()
    p.communicate(timeout=60)


def fullstack(tmp):
    rc, out = run([SPM, "new", "shop", "--template", "fullstack"], tmp)
    proj = os.path.join(tmp, "shop")
    files = ["AGENTS.md", "CLAUDE.md", "README.md", "backend/salivo.toml", "backend/src/main.sal", "backend/src/api.sal",
             "frontend/salivo.toml", "frontend/src/main.sal", "frontend/src/app.sal", "frontend/public/index.html",
             "frontend/public/style.css", "frontend/public/salivo_browser.mjs"]
    check("fullstack.scaffold", rc == 0 and all(os.path.isfile(os.path.join(proj, f)) for f in files), out[-300:] if rc else "")
    rc, out = run([SPM, "new", "shop", "--template", "fullstack"], tmp)
    check("fullstack.noOverwrite", rc != 0, "a second scaffold into the same folder is refused")
    rc, out = run([SF, "build", ".", "--target", "wasm32"], os.path.join(proj, "frontend"))
    wasm = os.path.join(proj, "frontend", "build", "frontend.wasm")
    check("fullstack.frontendBuild", rc == 0 and os.path.isfile(wasm), out[-400:] if rc else "multi-module wasm32 package")
    port = 18181
    p = serve(os.path.join(proj, "backend"), port)
    check("fullstack.backendRuns", p is not None)
    if not p:
        return
    try:
        for path, ctype in (("/", "text/html"), ("/api/health", "application/json"), ("/api/hello", "text/plain"),
                            ("/frontend.wasm", "application/wasm"), ("/salivo_browser.mjs", "text/javascript"), ("/style.css", "text/css")):
            st, ct, body = get(port, path)
            good = st == 200 and ct.startswith(ctype)
            if path == "/frontend.wasm":
                good = good and body == open(wasm, "rb").read()
            check("fullstack.serve " + path, good, f"{st} {ct} {len(body)} bytes")
        for path in ("/../AGENTS.md", "/..%2fAGENTS.md", "/missing.png"):
            try:
                get(port, path)
                check("fullstack.refuse " + path, False, "served")
            except urllib.error.HTTPError as e:
                check("fullstack.refuse " + path, e.code in (400, 404), str(e.code))
        browser = next((b for b in BROWSERS if os.path.exists(b)), None)
        if browser:
            dom = subprocess.run([browser, "--headless=new", "--disable-gpu", "--virtual-time-budget=8000", "--dump-dom",
                                  f"http://127.0.0.1:{port}/"], capture_output=True, text=True, timeout=120).stdout
            check("fullstack.browser", "Hello from the Salivo backend!" in dom and 'id="increment"' in dom,
                  "the wasm UI rendered the backend's greeting")
        else:
            check("fullstack.browser", False, "no Chrome or Edge found")
    finally:
        stop(p)


def web(tmp):
    rc, out = run([SPM, "new", "api", "--template", "web"], tmp)
    proj = os.path.join(tmp, "api")
    check("web.scaffold", rc == 0 and os.path.isfile(os.path.join(proj, "src", "api.sal")), out[-300:] if rc else "")
    port = 18182
    p = serve(proj, port)
    check("web.runs", p is not None)
    if p:
        try:
            st, ct, body = get(port, "/api/hello")
            check("web.api", st == 200 and body == b"Hello from the Salivo backend!", f"{st} {body[:40]!r}")
        finally:
            stop(p)


def game(tmp):
    rc, out = run([SPM, "new", "arena", "--template", "game"], tmp)
    proj = os.path.join(tmp, "arena")
    check("game.scaffold", rc == 0, out[-300:] if rc else "")
    rc, out = run([SPM, "build"], proj)
    check("game.build", rc == 0 and "Stage 3 cannot compile" not in out, out[-400:] if rc else "")


def main():
    tmp = tempfile.mkdtemp(prefix="salivo_scaffold_")
    try:
        fullstack(tmp)
        web(tmp)
        game(tmp)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    print(f"DONE {sum(results)} passed {len(results) - sum(results)} failed")
    sys.exit(0 if all(results) else 1)


if __name__ == "__main__":
    main()
