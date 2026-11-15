# SPDX-License-Identifier: FSL-1.1-Apache-2.0
"""Phase 7e gate 5 (D7.27): how many loops the trip proof covers, by reason.

    python insn_coverage.py FILE.sal ...

Each program is built with Stage 3 + Kiln and a certificate (KILN_SALIVOC selects the compiler; set
SALIVO_OPT_LEVEL-style options through the environment as the build would). The certificate's
`instructions.loops` gives the loops of every Kiln function in the executable (the program's own and the
Stage 3 runtime functions it links): proven, and unproven by requirement. Prints one row per program and
the totals.
"""
import json
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(HERE)))
SALIVOC = os.environ.get("KILN_SALIVOC") or os.path.expanduser(r"~\.salivo\bin\salivoc.exe")

REASONS = {
    "1": "no `cmp reg, imm; jcc` exit test",
    "2": "exit condition not jl/jle/jb/jbe/jne",
    "3": "exit test does not dominate a latch",
    "4": "counter not written once by add/sub/inc/lea",
    "5": "counter update in an inner loop",
    "6": "counter update does not precede the test",
    "7": "update and compare widths differ",
    "8": "no single entry edge",
    "9": "entry value not a constant mov/xor",
    "10": "entry/step/bound outside the proven range",
}


def build(src, work):
    name = os.path.splitext(os.path.basename(src))[0]
    exe = os.path.join(work, name + ".exe")
    cert = os.path.join(work, name + ".json")
    env = dict(os.environ, SALIVO_SOURCE_FILE=os.path.abspath(src), SALIVO_BOOTSTRAP_OUTPUT=exe,
               SALIVO_STAGE3_DIR=os.path.join(ROOT, "compiler", "stage3"), SALIVO_STD_DIR=os.path.join(ROOT, "std"),
               SALIVO_BACKEND="kiln", SALIVO_CERTIFY="1", SALIVO_BUDGET=cert)
    r = subprocess.run([SALIVOC], capture_output=True, text=True, env=env, timeout=600)
    if r.returncode != 0 or not os.path.exists(cert):
        return None, (r.stdout + r.stderr)[-200:]
    return json.load(open(cert, encoding="utf-8"))["safety"]["instructions"], ""


def main():
    total_ok, total_by, bounded = 0, {}, 0
    with tempfile.TemporaryDirectory() as work:
        for src in sys.argv[1:]:
            ins, err = build(src, work)
            name = os.path.basename(src)
            if ins is None:
                print("%-34s BUILD FAILED %s" % (name, err))
                continue
            lp = ins["loops"]
            by = lp["byReason"]
            main_b = ins["main"]
            bounded += main_b is not None
            total_ok += lp["proven"]
            for k, v in by.items():
                total_by[k] = total_by.get(k, 0) + v
            print("%-34s main %-10s loops proven %-4d unproven %-4d %s" % (
                name, main_b, lp["proven"], lp["unproven"], " ".join("%s:%d" % kv for kv in sorted(by.items(), key=lambda kv: int(kv[0])))))
    n_bad = sum(total_by.values())
    print("\nprograms with a bounded main: %d of %d" % (bounded, len(sys.argv) - 1))
    print("loops proven %d, unproven %d" % (total_ok, n_bad))
    for k in sorted(total_by, key=int):
        print("  %-3s %-52s %d" % (k, REASONS[k], total_by[k]))


if __name__ == "__main__":
    main()
