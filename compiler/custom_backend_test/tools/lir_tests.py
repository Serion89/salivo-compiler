# SPDX-License-Identifier: FSL-1.1-Apache-2.0
"""Runs the LIR tests: python compiler/custom_backend_test/tools/lir_tests.py [--no-build]

lir_tests/*.lir must round-trip (parse, print == input without comment lines), verify, and run in
the interpreter with the expected output and result:
    ; exit: N        result of @main (or the code passed to exit)
    ; trap: TEXT     the interpreter traps with this reason
    ; out: LINE      one line of program output (in order)
lir_tests/bad/*.lir must be rejected with the code in "; error: LIR0xx".
"""
import glob
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(HERE)))
EXE = os.path.join(ROOT, "build", "custom_backend_test" + (".exe" if os.name == "nt" else ""))


def run(path):
    r = subprocess.run([EXE, "lir-run", path], capture_output=True, text=True)
    return r.stdout.replace("\r\n", "\n"), r.stderr


def meta(path, key):
    return [l[len(key) + 4:].rstrip("\n") for l in open(path) if l.startswith("; " + key + ":")]


def check_good(path):
    out, err = run(path)
    lines = out.split("\n")
    if lines[0] != "ROUNDTRIP ok":
        return "round trip failed:\n" + out
    if lines[1] != "VERIFY ok":
        return lines[1]
    if lines[2] != "RUN":
        return "no RUN marker:\n" + out + err
    body = "\n".join(lines[3:]).rstrip("\n")
    cut = body.rfind("\n")
    program, result = body[:cut], body[cut + 1:]
    want_out = "\n".join(meta(path, "out"))
    program = program.rstrip("\n")
    if program != want_out:
        return "output %r, expected %r" % (program, want_out)
    trap = meta(path, "trap")
    want = ("TRAP " + trap[0]) if trap else ("EXIT " + meta(path, "exit")[0])
    if result != want:
        return "result %r, expected %r" % (result, want)
    return ""


def check_bad(path):
    out, _ = run(path)
    code = meta(path, "error")[0]
    got = [l for l in out.split("\n") if l.startswith("PARSE ") or l.startswith("VERIFY ")]
    if not got or got[0] == "VERIFY ok":
        return "accepted, expected " + code
    if code not in got[0]:
        return "%s, expected %s" % (got[0], code)
    return ""


def main():
    if "--no-build" not in sys.argv:
        b = subprocess.run(["sf", "build", "compiler/custom_backend_test", "--compiler", "rust"], cwd=ROOT, capture_output=True, text=True)
        if b.returncode != 0:
            sys.exit("sandbox build failed:\n" + b.stdout + b.stderr)
    fails = 0
    good = sorted(glob.glob(os.path.join(HERE, "lir_tests", "*.lir")))
    bad = sorted(glob.glob(os.path.join(HERE, "lir_tests", "bad", "*.lir")))
    for path in good:
        e = check_good(path)
        if e:
            fails += 1
            print("FAIL %s: %s" % (os.path.basename(path), e))
    for path in bad:
        e = check_bad(path)
        if e:
            fails += 1
            print("FAIL bad/%s: %s" % (os.path.basename(path), e))
    print("lir tests: %d valid, %d malformed, %d failed" % (len(good), len(bad), fails))
    sys.exit(1 if fails else 0)


if __name__ == "__main__":
    main()
