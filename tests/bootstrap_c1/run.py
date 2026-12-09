"""Smoke test of the Rust-built bootstrap compiler C1: the CI SDK workflow bootstraps from it (no installed
Stage 3 seed there), so a bug that only C1 has breaks every installer build while local, Stage-3-seeded
bootstraps stay green. Builds C1 with the Rust pipeline, compiles each program here with it and runs it.

    python tests/bootstrap_c1/run.py [--c1=PATH] [name ...]

--c1 reuses a C1 built before. Each program prints "OK <name>" and exits 0.
"""
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
EXE = ".exe" if os.name == "nt" else ""
OUT = os.path.join(ROOT, "build", "bootstrap_c1")

# name: needs SALIVO_RUNTIME_TEST=1 (a salivo_* function in a user file)
TESTS = {"nested_let": True, "channel_close": False, "runtime_calls": False}


def main():
    c1 = ""
    names = []
    for a in sys.argv[1:]:
        if a.startswith("--c1="):
            c1 = a[5:]
        else:
            names.append(a)
    names = names or list(TESTS)
    os.makedirs(OUT, exist_ok=True)
    env = dict(os.environ)
    env["SALIVO_STAGE3_DIR"] = os.path.join(ROOT, "compiler", "stage3")
    env["SALIVO_STD_DIR"] = env["SALIVO_STD_PATH"] = os.path.join(ROOT, "std")
    if not c1:
        sf = os.path.join(ROOT, "target", "release", "sf" + EXE)
        built = os.path.join(ROOT, "build", "stage3" + EXE)
        if os.path.exists(built):
            os.remove(built)
        r = subprocess.run([sf, "build", "compiler/stage3", "--compiler", "rust"], cwd=ROOT, env=env,
                           capture_output=True, text=True)
        if not os.path.exists(built):
            print("FAIL building C1 with the Rust pipeline\n" + (r.stdout + r.stderr)[-2000:])
            return 1
        c1 = os.path.join(OUT, "c1" + EXE)
        os.replace(built, c1)
    failed = 0
    for name in names:
        exe = os.path.join(OUT, name + EXE)
        if os.path.exists(exe):
            os.remove(exe)
        cenv = dict(env)
        cenv["SALIVO_SOURCE_FILE"] = os.path.join(HERE, name + ".sal")
        cenv["SALIVO_BOOTSTRAP_OUTPUT"] = exe
        if TESTS.get(name):
            cenv["SALIVO_RUNTIME_TEST"] = "1"
        r = subprocess.run([c1], env=cenv, capture_output=True, text=True)
        if not os.path.exists(exe):
            lines = [l for l in (r.stdout + r.stderr).splitlines() if "Error" in l]
            print("FAIL %s compile\n    %s" % (name, "\n    ".join(lines[:5])))
            failed += 1
            continue
        r = subprocess.run([exe], capture_output=True, text=True)
        if r.returncode == 0 and ("OK " + name) in r.stdout:
            print("PASS " + name)
        else:
            print("FAIL %s run (exit %d)\n    %s" % (name, r.returncode, r.stdout.strip()[-300:]))
            failed += 1
    print("FAILED: %d" % failed if failed else "ALL PASSED")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
