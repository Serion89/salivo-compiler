# SPDX-License-Identifier: FSL-1.1-ALv2
"""Leak audit: every test program must give back all the memory it allocates.

    python scripts/leak_audit.py --salivoc PATH [--backend llvm|kiln] [--jobs N] [--only SUBSTR] [--keep DIR] [files...]

Each program's `main` is renamed and called twice by a generated one. What is still allocated after the second call,
beyond what was allocated before it, is a leak: the first call may fill caches and globals, the second one may not.
Prints one line per leaking program and exits 1 when there is one. Programs that do not compile on their own, do not
have a plain `main`, or do not reach the end are listed as skipped, with the reason: they are not proven clean.
A program of REFUSED must not compile, and a program that starts itself with more arguments runs its own `main` there.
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
# programs that use the runtime's own features, which the compiler allows a user file only with this hook
RUNTIME_TEST = {"tests/test_kiln_speed_b.sal"}
# programs the compiler must refuse: they have no memory to give back
REFUSED = {"tests/test_global_errors.sal", "tests/test_hdr_bare.sal", "tests/test_hdr_std_dot.sal",
           "tests/test_hdr_typo_salio.sal", "tests/test_no_return_type.sal",
           "tests/test_tuple_match.sal"}  # the last one: Salivo has no tuple syntax, and none is planned


def rewrite(src, argc):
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
    # the program started by itself with more arguments than this audit gives it: a child, whose exit code counts
    child = "return leakAuditMain();" if ret and ret != "void" else "leakAuditMain(); return 0;"
    return src + """
pub func main() -> int {
    if (rtsysargc() > %d) { %s }
    let leakAuditStart = activeAllocations() + rtactiveallocations();
    %s
    let leakAuditBefore = activeAllocations() + rtactiveallocations();
    %s
    let leakAuditLeft = activeAllocations() + rtactiveallocations() - leakAuditBefore;
    outln("");
    outln("%s" + intstr(leakAuditLeft));
    outln("%s" + intstr(leakAuditBefore - leakAuditStart));
    return 0;
}
""" % (argc, child, first, second, MARK, HELD)


def audit(path, a, work):
    rel = os.path.relpath(path, ROOT).replace("\\", "/")
    at_root, args = RUN.get(rel, (False, []))
    with open(path, encoding="utf-8") as fh:
        src = rewrite(fh.read(), 1 + len(args))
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
    if rel in RUNTIME_TEST:
        env["SALIVO_RUNTIME_TEST"] = "1"
    try:
        c = subprocess.run([a.salivoc], env=env, capture_output=True, timeout=180, stdin=subprocess.DEVNULL)
        if rel in REFUSED:
            return rel, "accepted" if os.path.exists(exe) else "refused", 0
        if not os.path.exists(exe):
            errs = [l for l in (c.stdout + c.stderr).decode("utf-8", "replace").splitlines() if "rror" in l]
            return rel, None, "does not compile: " + (errs[0] if errs else "exit %d" % c.returncode)[:160]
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
    accepted = [r[0] for r in res if r[1] == "accepted"]
    refused = sum(1 for r in res if r[1] == "refused")
    res = [r for r in res if not isinstance(r[1], str)]
    for rel in accepted:
        print("ACCEPTED     %s: must be refused by the compiler" % rel)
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
    print("%s: %d programs, %d clean, %d leaking, %d skipped, %d refused as they must be" % (
        a.backend, len(res), sum(1 for r in res if r[1] == 0), len(leaks), sum(1 for r in res if r[1] is None), refused))
    return 1 if leaks or accepted else 0


if __name__ == "__main__":
    sys.exit(main())
