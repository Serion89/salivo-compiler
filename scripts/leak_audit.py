# SPDX-License-Identifier: FSL-1.1-ALv2
"""Leak audit: every test program must give back all the memory it allocates.

    python scripts/leak_audit.py --salivoc PATH [--backend llvm|kiln] [--jobs N] [--only SUBSTR] [--keep DIR] [files...]

Each program's `main` is renamed and called twice by a generated one. What is still allocated after the second call,
beyond what was allocated before it, is a leak: the first call may fill caches and globals, the second one may not.
Prints one line per leaking program and exits 1 when there is one. Programs that do not compile on their own, do not
have a plain `main`, or do not reach the end are listed as skipped, with the reason: they are not proven clean.
"""
import argparse
import concurrent.futures as cf
import glob
import os
import re
import subprocess
import sys
import tempfile

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
MAIN = re.compile(r"^(?:pub\s+)?func\s+main\s*\(\s*\)\s*(->\s*(\w+)\s*)?\{", re.M)
MODULE = re.compile(r"^\s*module\s+[\w.]+\s*;", re.M)
MARK = "@@leak-audit "
HELD = "@@leak-held "
# programs that need their repository or the arguments the cargo tests give them: (working directory is the repo root?, arguments)
RUN = {
    "tests/stdlib/stdlib_toml_test.sal": (True, []),
    "tests/stdlib/sys_test.sal": (False, ["--name", "Ada", "-v", "--count=3", "input.txt"]),
}


def rewrite(src):
    m = MAIN.search(src)
    if not m or len(MAIN.findall(src)) != 1:
        return None
    ret = m.group(2)
    call = "leakAuditMain();"
    src = src[:m.start()] + "func leakAuditMain() %s{" % (m.group(1) or "") + src[m.end():]
    head = "\n"
    if not re.search(r"><salivo\.std\.mem::\{[^}]*\bactiveAllocations\b", src):
        head = "\n><salivo.std.mem::{activeAllocations};\n"
    if not re.search(r"><salivo\.std\.core::\{[^}]*\boutln\b", src):
        head += "><salivo.std.core::{outln};\n"
    mod = MODULE.search(src)
    at = mod.end() if mod else 0
    src = src[:at] + head + src[at:]
    first = "let _a = %s" % call if ret and ret != "void" else call
    second = "let _b = %s" % call if ret and ret != "void" else call
    return src + """
pub func main() -> int {
    let leakAuditStart = activeAllocations();
    %s
    let leakAuditBefore = activeAllocations();
    %s
    let leakAuditLeft = activeAllocations() - leakAuditBefore;
    outln("");
    outln("%s" + intstr(leakAuditLeft));
    outln("%s" + intstr(leakAuditBefore - leakAuditStart));
    return 0;
}
""" % (first, second, MARK, HELD)


def audit(path, a, work):
    rel = os.path.relpath(path, ROOT).replace("\\", "/")
    with open(path, encoding="utf-8") as fh:
        src = rewrite(fh.read())
    if src is None:
        return rel, None, "no single plain main"
    d = os.path.join(work, re.sub(r"\W", "_", rel))
    os.makedirs(d, exist_ok=True)
    sal, exe = os.path.join(d, "audit.sal"), os.path.join(d, "audit.exe")
    with open(sal, "w", encoding="utf-8", newline="\n") as fh:
        fh.write(src)
    env = dict(os.environ, SALIVO_BACKEND=a.backend, SALIVO_SOURCE_FILE=sal.replace("\\", "/"),
               SALIVO_BOOTSTRAP_OUTPUT=exe.replace("\\", "/"), SALIVO_OPT="1",
               SALIVO_STAGE3_DIR=ROOT.replace("\\", "/") + "/compiler/stage3", SALIVO_STD_DIR=ROOT.replace("\\", "/") + "/std")
    try:
        c = subprocess.run([a.salivoc], env=env, capture_output=True, timeout=180, stdin=subprocess.DEVNULL)
        if not os.path.exists(exe):
            errs = [l for l in (c.stdout + c.stderr).decode("utf-8", "replace").splitlines() if "rror" in l]
            return rel, None, "does not compile: " + (errs[0] if errs else "exit %d" % c.returncode)[:160]
        at_root, args = RUN.get(rel, (False, []))
        r = subprocess.run([exe] + args, cwd=ROOT if at_root else d, env=env, capture_output=True, timeout=60, stdin=subprocess.DEVNULL)
    except subprocess.TimeoutExpired:
        return rel, None, "timeout"
    out = r.stdout.decode("utf-8", "replace")
    # whole lines only: a program may print its own source, markers included
    left = re.findall(r"^%s(-?\d+)\s*$" % re.escape(MARK), out, re.M)
    held = re.findall(r"^%s(-?\d+)\s*$" % re.escape(HELD), out, re.M)
    if not left:
        return rel, None, "did not reach the end (exit %d)" % r.returncode
    return rel, int(left[-1]), int(held[-1]) if held else 0


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--salivoc", required=True)
    p.add_argument("--backend", default="llvm", choices=("llvm", "kiln"))
    p.add_argument("--jobs", type=int, default=4)
    p.add_argument("--only", default="")
    p.add_argument("--keep", default="")
    p.add_argument("files", nargs="*")
    a = p.parse_args()
    a.salivoc = os.path.abspath(a.salivoc)
    files = [os.path.abspath(f) for f in a.files] or sorted(
        f for pat in ("tests/*.sal", "tests/stdlib/*.sal", "tests/stage36_3/*.sal") for f in glob.glob(os.path.join(ROOT, pat)))
    files = [f for f in files if a.only in f]
    work = a.keep or tempfile.mkdtemp(prefix="leak_audit_")
    with cf.ThreadPoolExecutor(a.jobs) as ex:
        res = list(ex.map(lambda f: audit(f, a, work), files))
    leaks = sorted((r for r in res if r[1]), key=lambda r: -abs(r[1]))
    for rel, n, _ in leaks:
        print("LEAK %6d  %s" % (n, rel))
    for rel, n, why in res:
        if n is None:
            print("SKIP         %s: %s" % (rel, why))
    # what the first call leaves behind (globals, caches): freed again or replaced by the second call, never counted as a leak
    held = [(rel, why) for rel, n, why in res if n == 0 and why]
    for rel, h in held:
        print("HELD %6d  %s" % (h, rel))
    print("held by globals or caches after the first call: %d allocations in %d programs" % (sum(h for _, h in held), len(held)))
    print("%s: %d programs, %d clean, %d leaking, %d skipped" % (
        a.backend, len(res), sum(1 for r in res if r[1] == 0), len(leaks), sum(1 for r in res if r[1] is None)))
    return 1 if leaks else 0


if __name__ == "__main__":
    sys.exit(main())
