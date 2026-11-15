# SPDX-License-Identifier: FSL-1.1-Apache-2.0
"""Phase 2 self-host check: the Stage 3 compiler, round-tripped through LIR, must compile exactly
like the original.

    python compiler/custom_backend_test/tools/ll_selfhost.py [--native]

--native (phase 3): compiler B is built by our x64 codegen (`ll-obj`) instead of `ll-rt`.

1. The installed Stage 3 (salivoc) compiles compiler/stage3 at -O0, keeping the .ll: compiler A.
2. ll-rt lowers A's .ll to LIR and prints LLVM IR back; clang links it: compiler B.
3. A and B each compile compiler/stage3 and a few test programs with SALIVO_REPRODUCIBLE=1.
   Every output binary from B must be byte-identical to A's.
"""
import hashlib
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(HERE)))
sys.path.insert(0, HERE)
from ll_diff import EXE, SALIVOC, link, run  # noqa: E402

PROGRAMS = ["tests/test_stage35_1_arrays.sal", "tests/test_stage35_2_strings.sal", "tests/test_std_collections.sal"]


def compile_with(compiler, src, out, self_host):
    env = dict(os.environ, SALIVO_BOOTSTRAP_OUTPUT=out, SALIVO_STAGE3_DIR=os.path.join(ROOT, "compiler", "stage3"),
               SALIVO_STD_DIR=os.path.join(ROOT, "std"), SALIVO_OPT="0", SALIVO_REPRODUCIBLE="1", SALIVO_TARGET_OS="windows",
               SOURCE_DATE_EPOCH="1700000000")
    if self_host:
        env["SALIVO_BOOTSTRAP_SELF"] = compiler
    else:
        env["SALIVO_SOURCE_FILE"] = os.path.join(ROOT, src)
    code, outp, err = run([compiler], env=env, timeout=1800)
    if code != 0 or not os.path.exists(out):
        sys.exit("compile failed with %s:\n%s%s" % (compiler, outp[-2000:], err[-2000:]))


def sha(path):
    return hashlib.sha256(open(path, "rb").read()).hexdigest()


def main():
    with tempfile.TemporaryDirectory() as work:
        a = os.path.join(work, "a.exe")
        compile_with(SALIVOC, None, a, True)
        native = "--native" in sys.argv
        rt = os.path.join(work, "a.obj" if native else "a.rt.ll")
        code, out, err = run([EXE, "ll-obj" if native else "ll-rt", a + ".ll", rt], timeout=1800)
        if code != 0:
            sys.exit("lowering failed: " + out)
        b = os.path.join(work, "b.exe")
        code, out, err = link(rt, b)
        if code != 0:
            sys.exit("clang failed: " + (out + err)[-3000:])
        fails = 0
        jobs = [("compiler/stage3 (self)", None, True)] + [(p, p, False) for p in PROGRAMS]
        for label, src, selfh in jobs:
            oa = os.path.join(work, "outA.exe")
            ob = os.path.join(work, "outB.exe")
            compile_with(a, src, oa, selfh)
            compile_with(b, src, ob, selfh)
            same = sha(oa) == sha(ob)
            fails += 0 if same else 1
            print("%-4s %s" % ("OK" if same else "DIFF", label))
        print("ll_selfhost: %d of %d identical" % (len(jobs) - fails, len(jobs)))
        sys.exit(1 if fails else 0)


if __name__ == "__main__":
    main()
