# SPDX-License-Identifier: FSL-1.1-Apache-2.0
"""Capability check (D3.9): build programs with Kiln and show what their reachable code can do.

    python compiler/custom_backend_test/tools/cap_check.py [--deny CATS] files.sal ...

For each program: Stage 3 emits the IR, `ll-obj` writes the COFF object, and Kiln's linker links it
with --manifest (prints the capability set) and, with --deny, enforces the policy (prints the
violation and the function that reaches it, or OK).
"""
import os
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import ll_diff  # noqa: E402
from ll_diff import EXE, SALIVOC, ROOT, RUNTIME, LIBS, run, lib_dirs  # noqa: E402


def main():
    args = sys.argv[1:]
    deny = ""
    if "--deny" in args:
        i = args.index("--deny")
        deny = args[i + 1]
        del args[i:i + 2]
    objs = [os.path.join(ROOT, "target", "stage3_%s_runtime.o" % n) for n in RUNTIME]
    objs += [os.path.join(ROOT, "target", "stage3_sqlite3.o"), os.path.join(ROOT, "target", "stage3_runtime_shims.o")]
    bad = 0
    with tempfile.TemporaryDirectory() as work:
        for src in args:
            name = os.path.splitext(os.path.basename(src))[0]
            exe = os.path.join(work, name + ".exe")
            env = dict(os.environ, SALIVO_SOURCE_FILE=os.path.abspath(src), SALIVO_BOOTSTRAP_OUTPUT=exe,
                       SALIVO_STAGE3_DIR=os.path.join(ROOT, "compiler", "stage3"), SALIVO_STD_DIR=os.path.join(ROOT, "std"), SALIVO_OPT="0")
            run([SALIVOC], env=env, timeout=300)
            if not os.path.exists(exe + ".ll"):
                print("SKIP  %s (Stage 3 did not build it)" % src)
                continue
            obj = os.path.join(work, name + ".obj")
            code, out, err = run([EXE, "ll-obj", exe + ".ll", obj], timeout=300)
            if code != 0:
                print("LOWER %s %s" % (src, out.strip()[:300]))
                bad += 1
                continue
            cmd = [EXE, "link", os.path.join(work, name + ".k.exe")]
            for d in lib_dirs(obj):
                cmd += ["-L", d]
            for lib in ["msvcrt", "vcruntime", "ucrt", "kernel32"] + [l[2:] for l in LIBS]:
                cmd += ["-l", lib]
            caps = os.path.join(work, name + ".caps")
            code, out, err = run(cmd + ["--manifest", caps] + [obj] + objs, timeout=600)
            text = open(caps).read() if os.path.exists(caps) else out
            print("== %s\n%s" % (src, text.rstrip()))
            if deny:
                code, out, err = run(cmd + ["--deny", deny] + [obj] + objs, timeout=600)
                print("deny %s: %s" % (deny, out.strip()))
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
