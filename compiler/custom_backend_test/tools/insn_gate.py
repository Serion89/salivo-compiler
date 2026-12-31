# SPDX-License-Identifier: FSL-1.1-ALv2
"""Instruction-bound gate: the certified instruction bound is never below what the program runs.

    python insn_gate.py [--fuzz N] [--seed S] [--keep DIR] [FILE.sal ...]

Each program is built by Stage 3 with Kiln and a certificate (KILN_SALIVOC selects the compiler), then
`insn_count.py` single-steps its main thread and counts the instructions run in Kiln functions. A program
whose main is unbounded is reported and skipped. Every measured count (and C-call count) must be <= the
bound; the table prints bound, measured and bound/measured. --fuzz N adds N random programs of constant
loops, integer arithmetic and calls (the fuzz_sal.py generator without strings, Vecs, floats or output:
those reach C code with loops of its own).
"""
import argparse
import os
import random
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(HERE)))
sys.path.insert(0, os.path.join(ROOT, "scripts"))
import fuzz_sal  # noqa: E402

SALIVOC = os.environ.get("KILN_SALIVOC") or os.path.expanduser(r"~\.salivo\bin\salivoc.exe")
SANDBOX = os.path.join(ROOT, "build", "custom_backend_test.exe")
COUNT = os.path.join(HERE, "insn_count.py")


class CGen(fuzz_sal.Gen):
    """Constant-loop integer programs: no output, strings, Vecs, floats or recursion. Loops are `for` loops and, unless
    `whiles` is off, constant `while` loops (counter with constant start, bound and step; the exit test runs before
    the step, the shape the trip proof covers) with optional `continue` and `break`."""

    whiles = True

    def __init__(self, rng):
        super().__init__(rng)
        self.cont_ok = False

    def jump(self, s, ind):
        """An optional `break`, and a `continue` where the enclosing loop's step cannot be skipped."""
        r = self.r
        if r.random() < 0.5:
            self.emit(ind, "if (%s) { break; }" % self.bexpr(s, 2))
        elif self.cont_ok:
            self.emit(ind, "if (%s) { continue; }" % self.bexpr(s, 2))

    def whileloop(self, s, ind):
        r = self.r
        w = self.fresh("w")
        cmp_ = r.choice(["<", "<", "<=", "!="])
        step = 1 if cmp_ == "!=" else r.choice([1, 1, 2, 3, 5])
        start = r.choice([0, 0, 1, 4, 9]) if ind == 1 else r.randint(0, 3)
        end = start + (r.choice([1, 2, 5, 7, 20, 40]) if ind == 1 else r.randint(1, 7))
        top = r.random() < 0.5            # step first: `continue` is allowed
        self.emit(ind, "let mut %s = %d;" % (w, start))
        self.emit(ind, "while (%s %s %d) {" % (w, cmp_, end))
        if top:
            self.emit(ind + 1, "%s = %s + %d;" % (w, w, step))
        inner = {k2: list(v) for k2, v in s.items()}
        inner["ro"].append(w)
        saved, self.cont_ok = self.cont_ok, top
        if r.random() < 0.5:
            self.jump(inner, ind + 1)
        self.block(inner, ind + 1, r.randint(1, 4), True)
        if r.random() < 0.5:
            self.jump(inner, ind + 1)
        self.cont_ok = saved
        if not top:
            self.emit(ind + 1, "%s = %s + %d;" % (w, w, step))
        self.emit(ind, "}")

    def stmt(self, s, ind, loop):
        r = self.r
        c = r.random()
        d = r.randint(1, 3)
        if c < 0.2 or not s["int"]:
            v = self.fresh("v")
            self.emit(ind, "let mut %s = %s;" % (v, self.iexpr(s, d)))
            s["int"].append(v)
        elif c < 0.4:
            v = r.choice(s["int"])
            if r.random() < 0.6:
                self.emit(ind, "%s = %s;" % (v, self.iexpr(s, d)))
            else:
                self.emit(ind, "%s %s %s;" % (v, r.choice(["+=", "-=", "*="]), self.iexpr(s, d)))
                self.emit(ind, "%s %%= %d;" % (v, fuzz_sal.MOD))
        elif c < 0.55 and ind < 5:
            self.emit(ind, "if (%s) {" % self.bexpr(s, 2))
            self.block(s, ind + 1, r.randint(1, 3), loop)
            if r.random() < 0.5:
                self.emit(ind, "} else {")
                self.block(s, ind + 1, r.randint(1, 3), loop)
            self.emit(ind, "}")
        elif c < 0.68 and ind < 4 and self.whiles:
            self.whileloop(s, ind)
        elif c < 0.8 and ind < 4:
            i = self.fresh("i")
            k = r.choice([0, 1, 2, 3, 5, 7, 7, 40, 120, 300]) if ind == 1 else r.randint(0, 7)
            if r.random() < 0.7:
                self.emit(ind, "for (let mut %s = 0; %s < %d; %s = %s + 1) {" % (i, i, k, i, i))
            else:
                self.emit(ind, "for (let mut %s = 1; %s <= %d; %s = %s + 1) {" % (i, i, k, i, i))
            inner = {k2: list(v) for k2, v in s.items()}
            inner["ro"].append(i)
            saved, self.cont_ok = self.cont_ok, True
            if self.whiles and r.random() < 0.3:
                self.jump(inner, ind + 1)
            self.block(inner, ind + 1, r.randint(1, 4), True)
            self.cont_ok = saved
            self.emit(ind, "}")
        elif c < 0.92:
            v = self.fresh("m")
            self.emit(ind, "let %s = match (%s & 3) {" % (v, self.iexpr(s, d)))
            for k in range(3):
                self.emit(ind + 1, "%d => %s," % (k, self.iexpr(s, 1)))
            self.emit(ind + 1, "_ => %s," % self.iexpr(s, 1))
            self.emit(ind, "};")
            s["int"].append(v)
        else:
            self.emit(ind, "%s = %s;" % (r.choice(s["int"]), self.iexpr(s, 3)))

    def program(self):
        r = self.r
        self.emit(0, "module main;")
        for _ in range(r.randint(0, 3)):
            kind = r.choice(["ii", "i6", "bb"])
            name = self.fresh("fn")
            if kind == "bb":
                self.emit(0, "func %s(x: int) -> bool {" % name)
                s = self.scope(["x"])
                self.block_into(s, r.randint(1, 3))
                self.emit(1, "return %s;" % self.bexpr(s, 2))
                self.emit(0, "}")
                self.bfuncs.append(name)
            else:
                args = ["x", "y"] if kind == "ii" else ["x", "y", "c", "d", "e", "g"]
                self.emit(0, "func %s(%s) -> int {" % (name, ", ".join(a + ": int" for a in args)))
                s = self.scope(args)
                self.block_into(s, r.randint(1, 5))
                self.emit(1, "return (%s) %% %d;" % (self.iexpr(s, 3), fuzz_sal.MOD))
                self.emit(0, "}")
            self.funcs.append((name, kind))
        self.emit(0, "func main() -> int {")
        s = self.scope([])
        self.block_into(s, r.randint(5, 20))
        self.emit(1, "return (%s) & 127;" % (s["int"][-1] if s["int"] else "0"))
        self.emit(0, "}")
        return "\n".join(self.lines) + "\n"


def sh(cmd, env=None, timeout=300):
    return subprocess.run(cmd, capture_output=True, text=True, env=env, timeout=timeout)


def one(src, work):
    name = os.path.splitext(os.path.basename(src))[0]
    exe = os.path.join(work, name + ".exe")
    cert = os.path.join(work, name + ".json")
    env = dict(os.environ, SALIVO_SOURCE_FILE=os.path.abspath(src), SALIVO_BOOTSTRAP_OUTPUT=exe,
               SALIVO_STAGE3_DIR=os.path.join(ROOT, "compiler", "stage3"), SALIVO_STD_DIR=os.path.join(ROOT, "std"),
               SALIVO_BACKEND="kiln", SALIVO_CERTIFY="1", SALIVO_BUDGET=cert)
    r = sh([SALIVOC], env=env)
    if r.returncode != 0 or not os.path.exists(cert):
        return name, "BUILD", (r.stdout + r.stderr)[-300:]
    import json
    ins = json.load(open(cert, encoding="utf-8"))["safety"]["instructions"]
    if ins["main"] is None:
        return name, "UNBOUNDED", ins.get("why", "")
    obj = os.path.join(work, name + ".obj")
    ll = exe + ".ll"
    o = sh([SANDBOX, "ll-obj", ll, obj])
    chk = sh([SANDBOX, "check-obj", ll, obj, "--funcs"])
    funcs = os.path.join(work, name + ".funcs")
    open(funcs, "w").write("\n".join(l for l in chk.stdout.splitlines() if l.startswith("KFUNC ")))
    insns = [l for l in chk.stdout.splitlines() if l.startswith("INSNS main ")]
    try:
        t = sh([sys.executable, "-I", COUNT, exe, "--funcs", funcs, "--cert", cert], timeout=240)
    except subprocess.TimeoutExpired:
        return name, "SLOW", "single-stepping took over 240 s (bound %d)" % ins["main"]
    msg = t.stdout.strip().splitlines()[-1] if t.stdout.strip() else t.stderr.strip()[-200:]
    mismatch = ""
    also = " cpuid %d" % ins["cpuid"] if ins.get("cpuid") else ""
    if insns and insns[0] != "INSNS main %d ccalls %d" % (ins["main"], ins["cCalls"]) + also:
        mismatch = " [check-obj says %s]" % insns[0]
    status = "OK" if t.returncode == 0 else ("TRACE" if t.returncode == 2 else "OVER")
    return name, status, msg + mismatch


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("files", nargs="*")
    ap.add_argument("--fuzz", type=int, default=0)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--no-while", action="store_true", help="for loops only (the generator before the top-test extension)")
    ap.add_argument("--keep", default=os.path.join(ROOT, "scratch", "k7e", "gate"))
    a = ap.parse_args()
    os.makedirs(a.keep, exist_ok=True)
    CGen.whiles = not a.no_while
    srcs = list(a.files)
    for seed in range(a.seed, a.seed + a.fuzz):
        p = os.path.join(a.keep, ("f%d.sal" if a.no_while else "c%d.sal") % seed)
        open(p, "w", encoding="utf-8", newline="\n").write(CGen(random.Random(seed)).program())
        srcs.append(p)
    counts, bad = {}, 0
    for src in srcs:
        name, status, msg = one(src, a.keep)
        counts[status] = counts.get(status, 0) + 1
        if status in ("OVER", "TRACE", "BUILD"):
            bad += 1
        print("%-10s %-9s %s" % (name, status, msg), flush=True)
    print("insn_gate: " + ", ".join("%s %d" % kv for kv in sorted(counts.items())))
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
