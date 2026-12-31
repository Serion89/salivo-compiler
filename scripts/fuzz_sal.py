# SPDX-License-Identifier: FSL-1.1-ALv2
"""Kiln codegen fuzzer (PLAN phase 4.5): random typed Salivo programs, LLVM against Kiln.

    python scripts/fuzz_sal.py [--count N] [--jobs J] [--seed S] [--minutes M] [--keep DIR] [--debug]

Each program is built twice by the installed Stage 3 compiler (KILN_SALIVOC overrides it): once
through LLVM (the reference) and once with SALIVO_BACKEND=kiln, half of them with SALIVO_KILN_OPT=0.
Exit code and stdout must match. --debug builds the Kiln side with SALIVO_DEBUG=1 (sf -g: line
tables, symbols, no inlining). A mismatch, a Kiln build failure or a reference build failure
(a generator bug) saves the program under --keep (default scratch/fuzz_fail). Every int stays
inside (-MOD, MOD) and every divisor is nonzero, so no program traps or reaches undefined values.
"""
import argparse
import os
import random
import shutil
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SALIVOC = os.environ.get("KILN_SALIVOC") or os.path.expanduser(r"~\.salivo\bin\salivoc.exe")
MOD = 1000003


class Gen:
    def __init__(self, rng):
        self.r = rng
        self.lines = []
        self.n = 0
        # (name, kind): "ii" (int, int) -> int, "i6" six ints -> int, "rec" bounded recursion,
        # "p" (P) -> int, "mk" (int) -> P, "ff" float -> float, "bb" int -> bool
        self.funcs = []
        self.bfuncs = []

    def fresh(self, p):
        self.n += 1
        return "%s%d" % (p, self.n)

    def lit(self):
        c = self.r.random()
        if c < 0.6:
            return str(self.r.randint(-20, 20))
        if c < 0.8:
            return str(self.r.randint(-999999, 999999))
        if c < 0.9:
            return "0x%X" % self.r.randint(0, 0xFFFF)
        return "1_000"

    # scope: dict with lists "int" (assignable), "ro" (loop counters), "vec", "str", "p", "bool", "flt"
    def iexpr(self, s, d):
        r = self.r
        if d <= 0 or r.random() < 0.25:
            pool = s["int"] + s["ro"]
            if pool and r.random() < 0.75:
                return r.choice(pool)
            return self.lit()
        a = self.iexpr(s, d - 1)
        c = r.random()
        if c < 0.35:
            return "((%s %s %s) %% %d)" % (a, r.choice("+-*"), self.iexpr(s, d - 1), MOD)
        if c < 0.45:
            return "(%s %s ((%s & 15) + 1))" % (a, r.choice("/%"), self.iexpr(s, d - 1))
        if c < 0.55:
            return "(%s %s %s)" % (a, r.choice(["&", "|", "^"]), self.iexpr(s, d - 1))
        if c < 0.6:
            return "((%s & 1023) << (%s & 7))" % (a, self.iexpr(s, d - 1))
        if c < 0.65:
            return "(%s >> (%s & 7))" % (a, self.iexpr(s, d - 1))
        if c < 0.68:
            return "(- %s)" % a          # (the space: `--` is refused, SYN009)
        if c < 0.72:
            return "(~%s)" % a
        if c < 0.8 and self.funcs:
            name, kind = r.choice(self.funcs)
            if kind == "bb":
                return a
            if kind == "ii":
                return "%s(%s, %s)" % (name, a, self.iexpr(s, d - 1))
            if kind == "p" and s["p"]:
                return "%s(%s)" % (name, r.choice(s["p"]))
            if kind == "mk":
                return "%s(%s).%s" % (name, a, r.choice("ab"))
            if kind == "i6":
                return "%s(%s)" % (name, ", ".join([a] + [self.iexpr(s, d - 1) for _ in range(5)]))
            if kind == "rec":
                return "%s(%s & 7, %s)" % (name, a, self.iexpr(s, d - 1))
            if kind == "ff":
                return "(rtfloattoint(%s(%s)) %% %d)" % (name, self.fexpr(s, 1), MOD)

        if c < 0.83:
            return "((%s ^ 0x5DEECE66D) %% %d)" % (a, MOD)
        if c < 0.86 and s["vec"]:
            v = r.choice(s["vec"])
            return "get<int>(%s, (%s & 0x7FFFFFFF) %% veclen<int>(%s))" % (v, a, v)
        if c < 0.9 and s["p"]:
            return "%s.%s" % (r.choice(s["p"]), r.choice("ab"))
        if c < 0.93 and s["str"]:
            return "len(%s)" % r.choice(s["str"])
        if c < 0.96 and s["vec"]:
            return "veclen<int>(%s)" % r.choice(s["vec"])
        if c < 0.98 and s["flt"]:
            return "(rtfloattoint(%s) %% %d)" % (r.choice(s["flt"]), MOD)
        return a

    def bexpr(self, s, d):
        r = self.r
        c = r.random()
        if d > 0 and c < 0.2:
            return "(%s %s %s)" % (self.bexpr(s, d - 1), r.choice(["&&", "||"]), self.bexpr(s, d - 1))
        if d > 0 and c < 0.27:
            return "(!%s)" % self.bexpr(s, d - 1)
        if s["bool"] and c < 0.35:
            return r.choice(s["bool"])
        if self.bfuncs and c < 0.38:
            return "%s(%s)" % (r.choice(self.bfuncs), self.iexpr(s, d))
        if len(s["str"]) > 1 and c < 0.4:
            a, b = r.sample(s["str"], 2)
            return "(%s %s %s)" % (a, r.choice(["==", "!="]), b)
        if s["flt"] and c < 0.42:
            return "(%s %s %s)" % (r.choice(s["flt"]), r.choice(["<", ">", "<=", ">="]), self.fexpr(s, 1))
        return "(%s %s %s)" % (self.iexpr(s, d), r.choice(["<", ">", "<=", ">=", "==", "!="]), self.iexpr(s, d))

    def fexpr(self, s, d):
        r = self.r
        if d <= 0 or r.random() < 0.3:
            # float vars are not leaves, so every float stays under 1023^3 and rtfloattoint is exact
            return r.choice(["1.5", "0.25", "3.0", "-2.75", "rtinttofloat(%s & 1023)" % self.iexpr(s, 1)])
        a = self.fexpr(s, d - 1)
        if r.random() < 0.3:
            return "(%s / rtinttofloat((%s & 15) + 1))" % (a, self.iexpr(s, 1))
        return "(%s %s %s)" % (a, r.choice("+-*"), self.fexpr(s, d - 1))

    def emit(self, ind, text):
        self.lines.append("    " * ind + text)

    def block(self, s, ind, budget, loop):
        inner = {k: list(v) for k, v in s.items()}
        for _ in range(budget):
            self.stmt(inner, ind, loop)

    def stmt(self, s, ind, loop):
        r = self.r
        c = r.random()
        d = r.randint(1, 3)
        if c < 0.14 or not s["int"]:
            v = self.fresh("v")
            self.emit(ind, "let mut %s = %s;" % (v, self.iexpr(s, d)))
            s["int"].append(v)
        elif c < 0.3:
            v = r.choice(s["int"])
            k = r.random()
            if k < 0.6:
                self.emit(ind, "%s = %s;" % (v, self.iexpr(s, d)))
            else:
                op = r.choice(["+=", "-=", "*="])
                self.emit(ind, "%s %s %s;" % (v, op, self.iexpr(s, d)))
                self.emit(ind, "%s %%= %d;" % (v, MOD))
        elif c < 0.38:
            self.emit(ind, "outln($\"%s\");" % " ".join("{%s}" % x for x in r.sample(s["int"], min(3, len(s["int"])))))
        elif c < 0.48 and ind < 5:
            self.emit(ind, "if (%s) {" % self.bexpr(s, 2))
            self.block(s, ind + 1, r.randint(1, 3), loop)
            if r.random() < 0.5:
                self.emit(ind, "} else {")
                self.block(s, ind + 1, r.randint(1, 3), loop)
            self.emit(ind, "}")
        elif c < 0.56 and ind < 4:
            i = self.fresh("i")
            k = r.randint(0, 7)
            if r.random() < 0.5:
                self.emit(ind, "for (let mut %s = 0; %s < %d; %s = %s + 1) {" % (i, i, k, i, i))
            else:
                self.emit(ind, "let mut %s = 0;" % i)
                self.emit(ind, "while (%s < %d) {" % (i, k))
                self.emit(ind + 1, "%s = %s + 1;" % (i, i))
            inner = {k2: list(v) for k2, v in s.items()}
            inner["ro"].append(i)
            self.block(inner, ind + 1, r.randint(1, 4), True)
            self.emit(ind, "}")
        elif c < 0.6 and loop:
            self.emit(ind, "if (%s) { %s; }" % (self.bexpr(s, 1), r.choice(["break", "continue"])))
        elif c < 0.66:
            if not s["vec"] or r.random() < 0.3:
                v = self.fresh("w")
                self.emit(ind, "let mut %s = vecNew<int>();" % v)
                self.emit(ind, "%s = push<int>(%s, %s);" % (v, v, self.iexpr(s, d)))
                s["vec"].append(v)
            elif r.random() < 0.5:
                v = r.choice(s["vec"])
                self.emit(ind, "%s = push<int>(%s, %s);" % (v, v, self.iexpr(s, d)))
            else:
                v = r.choice(s["vec"])
                self.emit(ind, "set<int>(%s, (%s & 0x7FFFFFFF) %% veclen<int>(%s), %s);" % (v, self.iexpr(s, 1), v, self.iexpr(s, d)))
        elif c < 0.72:
            if not s["p"] or r.random() < 0.4:
                p = self.fresh("p")
                self.emit(ind, "let mut %s = P { a: %s, b: %s };" % (p, self.iexpr(s, d), self.iexpr(s, d)))
                s["p"].append(p)
            else:
                self.emit(ind, "%s.%s = %s;" % (r.choice(s["p"]), r.choice("ab"), self.iexpr(s, d)))
        elif c < 0.78:
            if not s["str"] or r.random() < 0.4:
                t = self.fresh("t")
                self.emit(ind, "let mut %s = \"%s\";" % (t, r.choice(["", "x", "abc", "hello world"])))
                s["str"].append(t)
            else:
                t = r.choice(s["str"])
                self.emit(ind, "%s = %s + $\"{%s},\";" % (t, t, self.iexpr(s, 1)))
                if r.random() < 0.3:
                    self.emit(ind, "outln(%s);" % t)
        elif c < 0.82:
            b = self.fresh("b")
            self.emit(ind, "let %s = %s;" % (b, self.bexpr(s, 2)))
            s["bool"].append(b)
        elif c < 0.86:
            f = self.fresh("f")
            self.emit(ind, "let %s = %s;" % (f, self.fexpr(s, 2)))
            s["flt"].append(f)
        elif c < 0.92:
            v = self.fresh("m")
            self.emit(ind, "let mut %s = match (%s & 3) {" % (v, self.iexpr(s, d)))
            for k in range(3):
                self.emit(ind + 1, "%d => %s," % (k, self.iexpr(s, 1)))
            self.emit(ind + 1, "_ => %s," % self.iexpr(s, 1))
            self.emit(ind, "};")
            s["int"].append(v)
        elif c < 0.96 and ind < 4:
            self.algebra(s, ind)
        else:
            v = r.choice(s["int"])
            self.emit(ind, "%s = %s;" % (v, self.iexpr(s, 3)))

    def algebra(self, s, ind):
        """A counting loop whose accumulators are linear in each other and polynomial in the counter:
        what Kiln folds into a closed form or a matrix power."""
        r = self.r
        accs = [self.fresh("a") for _ in range(r.randint(1, 3))]
        for a in accs:
            self.emit(ind, "let mut %s = %s;" % (a, self.lit()))
        i = self.fresh("i")
        start = r.choice(["0", "1", str(r.randint(-9, 9)), r.choice(s["int"])])
        end = "%s + %d" % (start, r.randint(0, 30))
        if start.lstrip("-").isdigit() and r.random() < 0.6:
            end = r.choice([str(r.randint(0, 40)), str(r.choice([1000, 65537, 100000]))])
        def term():
            k = r.randint(-5, 9)
            return r.choice([
                "%s * %d" % (r.choice(accs), k), r.choice(accs), "%s * %d" % (i, k),
                "%s * %s * %d" % (i, i, k), "%s * %s * %s" % (i, i, i), "(%s + %d) * (%s - %d)" % (i, k, i, k),
                r.choice(s["int"]), "%d" % k, "(%s << %d)" % (r.choice(accs), r.randint(0, 3))])
        self.emit(ind, "for (let mut %s = %s; %s < %s; %s = %s + 1) {" % (i, start, i, end, i, i))
        for a in accs:
            self.emit(ind + 1, "%s = %s;" % (a, " + ".join(term() for _ in range(r.randint(1, 3)))))
        self.emit(ind, "}")
        self.emit(ind, "outln($\"%s\");" % " ".join("{%s}" % a for a in accs))
        s["int"].extend(accs)

    @staticmethod
    def scope(ints):
        return {"int": list(ints), "ro": [], "vec": [], "str": [], "p": [], "bool": [], "flt": []}

    def program(self):
        r = self.r
        self.emit(0, "module main;")
        self.emit(0, "><salivo.std.core::{outln};")
        self.emit(0, "><salivo.std.collections::{Vec, vecNew, push, get, set, veclen};")
        self.emit(0, "struct P {")
        self.emit(1, "int a;")
        self.emit(1, "int b;")
        self.emit(0, "}")
        for _ in range(r.randint(0, 4)):
            kind = r.choice(["ii", "ii", "p", "mk", "i6", "rec", "ff", "bb"])
            name = self.fresh("fn")
            if kind == "ff":
                # float vars are never leaves of fexpr, so the result stays small (see fexpr)
                self.emit(0, "func %s(z: float) -> float {" % name)
                self.emit(1, "if (z > 100.0) {")
                self.emit(2, "return z / 7.0;")
                self.emit(1, "}")
                self.emit(1, "return (z * 1.5) - 0.25;")
                self.emit(0, "}")
                self.funcs.append((name, kind))
                continue
            if kind == "bb":
                self.emit(0, "func %s(x: int) -> bool {" % name)
                s = self.scope(["x"])
                self.block_into(s, r.randint(1, 4))
                self.emit(1, "return %s;" % self.bexpr(s, 2))
                self.emit(0, "}")
                self.funcs.append((name, kind))
                self.bfuncs.append(name)
                continue
            if kind == "rec":
                self.emit(0, "func %s(n: int, x: int) -> int {" % name)
                self.emit(1, "if (n <= 0) {")
                self.emit(2, "return x;")
                self.emit(1, "}")
                s = self.scope(["x"])
                s["ro"].append("n")
                self.block_into(s, r.randint(0, 3))
                self.emit(1, "return %s(n - 1, %s);" % (name, self.iexpr(s, 2)))
                self.emit(0, "}")
                # registered after its body: the body's only self-call is the decreasing one above
                self.funcs.append((name, kind))
                continue
            if kind == "i6":
                self.emit(0, "func %s(x: int, y: int, c: int, d: int, e: int, g: int) -> int {" % name)
                s = self.scope(["x", "y", "c", "d", "e", "g"])
            elif kind == "ii":
                self.emit(0, "func %s(x: int, y: int) -> int {" % name)
                s = self.scope(["x", "y"])
            elif kind == "p":
                self.emit(0, "func %s(q: P) -> int {" % name)
                s = self.scope([])
                s["p"].append("q")
            else:
                self.emit(0, "func %s(x: int) -> P {" % name)
                s = self.scope(["x"])
            self.block_into(s, r.randint(1, 6))
            if kind == "mk":
                self.emit(1, "return P { a: %s, b: %s };" % (self.iexpr(s, 2), self.iexpr(s, 2)))
            else:
                self.emit(1, "return (%s) %% %d;" % (self.iexpr(s, 3), MOD))
            self.emit(0, "}")
            self.funcs.append((name, kind))
        self.emit(0, "func main() -> int {")
        s = self.scope([])
        self.block_into(s, r.randint(5, 25))
        self.emit(1, "outln($\"%s\");" % " ".join("{%s}" % x for x in s["int"]))
        self.emit(1, "return (%s) & 127;" % (s["int"][-1] if s["int"] else "0"))
        self.emit(0, "}")
        return "\n".join(self.lines) + "\n"

    def block_into(self, s, n):
        for _ in range(n):
            self.stmt(s, 1, False)


def run(cmd, env=None, timeout=60):
    try:
        p = subprocess.run(cmd, capture_output=True, timeout=timeout, env=env)
        return p.returncode, p.stdout.decode("utf-8", "replace").replace("\r\n", "\n"), p.stderr.decode("utf-8", "replace")
    except subprocess.TimeoutExpired:
        return -999, "", "timeout"


def build(src, exe, extra):
    env = dict(os.environ, SALIVO_SOURCE_FILE=src, SALIVO_BOOTSTRAP_OUTPUT=exe,
               SALIVO_STAGE3_DIR=os.path.join(ROOT, "compiler", "stage3"), SALIVO_STD_DIR=os.path.join(ROOT, "std"))
    env.pop("SALIVO_BACKEND", None)
    env.update(extra)
    code, out, err = run([SALIVOC], env=env, timeout=300)
    return code == 0 and os.path.exists(exe), (out + err).strip()[-600:]


DEBUG = {}


def case(seed, work):
    src = os.path.join(work, "p%d.sal" % seed)
    with open(src, "w", encoding="utf-8") as f:
        f.write(Gen(random.Random(seed)).program())
    ref, kex = src[:-4] + ".exe", src[:-4] + ".kiln.exe"
    try:
        ok, msg = build(src, ref, {})
        if not ok:
            code, out, err = run(["sf", "check", src], timeout=120)
            if code != 0:
                return "GEN", "invalid program: " + (out + err).strip()[:300]
            return "REF", msg
        opt = "1" if seed % 2 else "0"
        ok, msg = build(src, kex, dict({"SALIVO_BACKEND": "kiln", "SALIVO_KILN_OPT": opt}, **DEBUG))
        if not ok:
            return "KILN", "opt=%s %s" % (opt, msg)
        a = run([ref], timeout=20)
        b = run([kex], timeout=20)
        if a[:2] != b[:2]:
            return "DIFF", "opt=%s exit %s vs %s; stdout %r vs %r" % (opt, b[0], a[0], b[1][-200:], a[1][-200:])
        return "OK", ""
    finally:
        for p in (ref, kex, ref + ".ll", kex + ".ll", src[:-4] + ".kiln.pdb", src[:-4] + ".pdb"):
            if os.path.exists(p):
                os.remove(p)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--count", type=int, default=100)
    ap.add_argument("--jobs", type=int, default=max(1, (os.cpu_count() or 2) - 2))
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--minutes", type=float, default=0)
    ap.add_argument("--keep", default=os.path.join(ROOT, "scratch", "fuzz_fail"))
    ap.add_argument("--print", type=int, help="print the program for one seed and exit")
    ap.add_argument("--debug", action="store_true", help="Kiln builds with SALIVO_DEBUG=1")
    a = ap.parse_args()
    if a.debug:
        DEBUG["SALIVO_DEBUG"] = "1"
    if a.print is not None:
        sys.stdout.write(Gen(random.Random(a.print)).program())
        return
    deadline = time.time() + a.minutes * 60 if a.minutes else None
    counts, bad = {}, 0
    with tempfile.TemporaryDirectory() as work, ThreadPoolExecutor(a.jobs) as pool:
        def one(seed):
            if deadline and time.time() > deadline:
                return seed, "TIME", ""
            return (seed,) + case(seed, work)
        for i, (seed, status, detail) in enumerate(pool.map(one, range(a.seed, a.seed + a.count))):
            counts[status] = counts.get(status, 0) + 1
            if status not in ("OK", "TIME"):
                bad += 1
                os.makedirs(a.keep, exist_ok=True)
                shutil.copy(os.path.join(work, "p%d.sal" % seed), a.keep)
                print("%-4s seed %d %s" % (status, seed, detail), flush=True)
            if (i + 1) % 1000 == 0:
                print("... %d done: %s" % (i + 1, counts), flush=True)
    print("fuzz_sal: " + ", ".join("%s %d" % kv for kv in sorted(counts.items())))
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
