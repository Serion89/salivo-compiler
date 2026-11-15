# SPDX-License-Identifier: FSL-1.1-Apache-2.0
"""Phase 2 oracle: Stage 3 LLVM IR -> LIR -> LLVM IR must behave like the original.

    python compiler/custom_backend_test/tools/ll_diff.py [--no-build] [--native] [files.sal ...]

--native (phase 3): step 2 uses `ll-obj` instead, our x64 codegen writing a COFF object.
--link=kiln (phase 3b): step 3 links with our own PE linker (`custom_backend_test link`) instead of clang.
--driver [--compiler=PATH]: Stage 3 itself builds the candidate with SALIVO_BACKEND=kiln (lift, isel,
  COFF and PE link in-process), compared with its clang build.

For each program (default: tests/*.sal and tests/integration/*.sal):
  1. Stage 3 compiles it (keeping its .ll) and the binary runs: the reference.
  2. `custom_backend_test ll-rt` lowers that .ll to LIR, verifies it and prints LLVM IR back.
  3. clang links the printed IR with the same runtime objects; the binary runs.
  4. stdout and exit code must match. Programs whose reference output differs between two runs
     are reported NONDET and not compared.
"""
import glob
import json
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(HERE)))
EXE = os.path.join(ROOT, "build", "custom_backend_test.exe")
# KILN_SALIVOC overrides the Stage 3 compiler (e.g. build/stage3.exe while the source tree is ahead of the install)
SALIVOC = os.environ.get("KILN_SALIVOC") or os.path.expanduser(r"~\.salivo\bin\salivoc.exe")
CLANG = r"C:\Program Files\LLVM\bin\clang.exe"
RUNTIME = ["task", "net", "sqlite", "aio", "db", "sys"]
LIBS = ["-lws2_32", "-luser32", "-ladvapi32", "-lbcrypt", "-lpdh", "-liphlpapi", "-lshell32", "-lgdi32", "-lversion"]


def run(cmd, cwd=None, timeout=120, env=None):
    try:
        r = subprocess.run(cmd, cwd=cwd, capture_output=True, timeout=timeout, env=env)
        return r.returncode, r.stdout.decode("utf-8", "replace").replace("\r\n", "\n"), r.stderr.decode("utf-8", "replace")
    except subprocess.TimeoutExpired:
        return -999, "", "timeout"


KILN_LINK = "--link=kiln" in sys.argv
if KILN_LINK:
    os.environ["SALIVO_KILN_LINK"] = "kiln"   # the object may carry Kiln-only relocations (SALIVO_KILN_IATCALL)
_DIRS = []


def lib_dirs(obj):
    """The library search path clang would give lld-link."""
    if not _DIRS:
        code, out, err = run([CLANG, "-###", "-fuse-ld=lld-link", obj])
        for tok in err.split('"'):
            if tok.lower().startswith("-libpath:"):
                _DIRS.append(tok[9:].replace("\\\\", "\\"))
    return _DIRS


def kiln_link(obj, exe):
    objs = [os.path.join(ROOT, "target", "stage3_%s_runtime.o" % n) for n in RUNTIME]
    objs += [os.path.join(ROOT, "target", "stage3_sqlite3.o"), os.path.join(ROOT, "target", "stage3_runtime_shims.o")]
    cmd = [EXE, "link", exe]
    for d in lib_dirs(obj):
        cmd += ["-L", d]
    for lib in ["msvcrt", "vcruntime", "ucrt", "kernel32"] + [l[2:] for l in LIBS]:
        cmd += ["-l", lib]
    code, out, err = run(cmd + [obj] + objs, timeout=600)
    return (0 if out.strip().endswith("OK") else 1), out, err


def link(ll, exe):
    if KILN_LINK:
        return kiln_link(ll, exe)
    objs = [os.path.join(ROOT, "target", "stage3_%s_runtime.o" % n) for n in RUNTIME]
    objs += [os.path.join(ROOT, "target", "stage3_sqlite3.o"), os.path.join(ROOT, "target", "stage3_runtime_shims.o")]
    cmd = [CLANG, "-Wno-override-module", "-O0", "-fuse-ld=lld-link", "-Wl,/Brepro", ll, "-o", exe,
           "-lmsvcrt", "-lucrt", "-llegacy_stdio_definitions", "-Xlinker", "/NODEFAULTLIB:libcmt"] + objs + LIBS + ["-Wl,/OPT:REF"]
    return run(cmd)


NATIVE = "--native" in sys.argv
DRIVER = "--driver" in sys.argv
# KILN_CERTIFY=1: --driver builds with SALIVO_CERTIFY (the reference LLVM build rejects it) and tallies each main's instruction bound
CERTIFY = os.environ.get("KILN_CERTIFY") == "1"
BOUNDS = []
# the Stage 3 compiler whose SALIVO_BACKEND=kiln path --driver tests (default: the installed one)
DRIVER_COMPILER = next((a.split("=", 1)[1] for a in sys.argv if a.startswith("--compiler=")), SALIVOC)


def check(src, work):
    name = os.path.splitext(os.path.basename(src))[0]
    ref = os.path.join(work, name + ".exe")
    env = dict(os.environ, SALIVO_SOURCE_FILE=os.path.abspath(src), SALIVO_BOOTSTRAP_OUTPUT=ref,
               SALIVO_STAGE3_DIR=os.path.join(ROOT, "compiler", "stage3"), SALIVO_STD_DIR=os.path.join(ROOT, "std"), SALIVO_OPT="0")
    code, out, err = run([SALIVOC], env=env, timeout=300)
    ll = ref + ".ll"
    if code != 0 or not os.path.exists(ll) or not os.path.exists(ref):
        return "SKIP", "Stage 3 did not build it"
    r1 = run([ref], cwd=work)
    r2 = run([ref], cwd=work)
    if r1[:2] != r2[:2]:
        return "NONDET", ""
    if DRIVER:
        kexe = os.path.join(work, name + ".kiln.exe")
        kenv = dict(env, SALIVO_BOOTSTRAP_OUTPUT=kexe, SALIVO_BACKEND="kiln")
        cert = os.path.join(work, name + ".cert.json")
        if CERTIFY:
            kenv.update(SALIVO_CERTIFY="1", SALIVO_BUDGET=cert)
        code, out, err = run([DRIVER_COMPILER], env=kenv, timeout=300)
        if code != 0 or not os.path.exists(kexe):
            return "KILN", (out + err).strip()[-400:]
        if CERTIFY:
            main_bound = json.load(open(cert, encoding="utf-8"))["safety"]["instructions"]["main"]
            BOUNDS.append((name, main_bound))
        r3 = run([kexe], cwd=work)
        if r3[:2] != r1[:2]:
            return "DIFF", "exit %s vs %s; stdout %r vs %r" % (r3[0], r1[0], r3[1][:200], r1[1][:200])
        return "OK", ""
    rt_ll = os.path.join(work, name + (".obj" if NATIVE else ".rt.ll"))
    code, out, err = run([EXE, "ll-obj" if NATIVE else "ll-rt", ll, rt_ll], timeout=300)
    if code != 0:
        return "LIFT", out.strip()[:400]
    rt_exe = os.path.join(work, name + ".rt.exe")
    code, out, err = link(rt_ll, rt_exe)
    if code != 0:
        return "CLANG", (out + err).strip()[:600]
    r3 = run([rt_exe], cwd=work)
    if r3[:2] != r1[:2]:
        return "DIFF", "exit %s vs %s; stdout %r vs %r" % (r3[0], r1[0], r3[1][:200], r1[1][:200])
    return "OK", ""


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    if "--no-build" not in sys.argv:
        b = run(["sf", "build", "compiler/custom_backend_test", "--compiler", "rust"], cwd=ROOT, timeout=600)
        if b[0] != 0:
            sys.exit("sandbox build failed:\n" + b[1] + b[2])
    files = args or sorted(glob.glob(os.path.join(ROOT, "tests", "*.sal")) + glob.glob(os.path.join(ROOT, "tests", "integration", "*.sal")))
    counts = {}
    with tempfile.TemporaryDirectory() as work:
        for src in files:
            status, detail = check(src, work)
            counts[status] = counts.get(status, 0) + 1
            if status not in ("OK", "SKIP"):
                print("%-6s %s %s" % (status, os.path.relpath(src, ROOT), detail))
    print("ll_diff: " + ", ".join("%s %d" % kv for kv in sorted(counts.items())))
    if CERTIFY:
        print("certified: %d of %d mains have an instruction bound" % (sum(1 for _, b in BOUNDS if b is not None), len(BOUNDS)))
        for n, b in BOUNDS:
            print("  %-40s %s" % (n, b))
    bad = sum(v for k, v in counts.items() if k not in ("OK", "SKIP", "NONDET"))
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
