"""Compile time must grow with the program, not with its square or cube.

    python tests/compile_time/run.py [--comp=PATH] [name ...]

Each case is a generated program of N and of 4 N parts. Four times the program takes four times as long where the
compiler is linear and sixteen times where it is quadratic (the values of each variable at each branch are: `records`);
above its limit a case fails. The time of the smallest program is taken off both.
"""
import os
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
HEAD = """module compile_time;
><salivo.std.core::{outln};
><salivo.std.collections::{Vec, vecNew, push, veclen};
struct P { a: string, v: Vec<int> }
func mk(i: int) -> P { return P { a: intstr(i), v: vecNew<int>() }; }
"""
MAIN = "func main() -> int { outln(intstr(r(3))); return 0; }\n"


def owners(n):
    """one function with n bindings that own a Vec, and a number that depends on all of them"""
    body = "".join("    let v%d = push<int>(vecNew<int>(), h); h = h + veclen<int>(v%d);\n" % (i, i) for i in range(n))
    return "func r(x: int) -> int { let mut h = x;\n" + body + "    return h; }\n"


def records(n):
    """one function with n records, each stored in a list in one branch and changed in the other"""
    body = "".join("    let mut p%d = mk(h); p%d.v = push<int>(p%d.v, 3); if (h > %d) { vv = push<P>(vv, p%d); } "
                   "else { p%d.a = \"q\"; h = h + len(p%d.a); }\n" % ((i,) * 7) for i in range(n))
    return "func r(x: int) -> int { let mut h = x; let mut vv = vecNew<P>();\n" + body + "    return h + veclen<P>(vv); }\n"


def structs(n):
    """n struct types, each used by a function of its own"""
    body = "".join("struct S%d { a: int, b: string }\nfunc g%d(s: S%d) -> int { return s.a + len(s.b); }\n" % (i, i, i) for i in range(n))
    return body + "func r(x: int) -> int { return g1(S1 { a: x, b: \"q\" }); }\n"


def literal(n):
    """one text of n lines of 60 letters"""
    return "func r(x: int) -> int { return x + len(\"" + ("x" * 60 + "\\n") * n + "\"); }\n"


def cases(n):
    """an enum with n variants that hold a number, and a match over all of them"""
    return ("enum E { " + ", ".join("A%d(int)" % i for i in range(n)) + " }\nfunc r(x: int) -> int { let e = E::A1(x); match e { " +
            ", ".join("E::A%d(k) => { return k + %d; }" % (i, i) for i in range(n)) + " } }\n")


def loops(n):
    return "func r(a: int) -> int {\n    let mut h = a;\n" + "".join("    for (let mut i%d = 0; i%d < 2; i%d = i%d + 1) { h = h + 1; }\n" % (i, i, i, i) for i in range(n)) + "    return h;\n}\n"


def branches(n):
    """one chain of n `else if`, each with a list of its own"""
    return ("func r(x: int) -> int { " + " else ".join("if (x == %d) { let v = vecNew<int>(); return %d + veclen<int>(v); }" % (i, i) for i in range(n)) +
            " return 0; }\n")


# name: (generator, N, what the compiler is asked for, limit)
CASES = {
    "owners": (owners, 250, {"SALIVO_CHECK_ONLY": "1"}, 12),
    "records": (records, 250, {"SALIVO_CHECK_ONLY": "1"}, 26),
    "structs": (structs, 1000, {"SALIVO_DUMP": "ir", "SALIVO_BACKEND": "llvm"}, 16),
    "literal": (literal, 80000, {"SALIVO_BACKEND": "kiln"}, 14),
    "branches": (branches, 500, {"SALIVO_CHECK_ONLY": "1"}, 12),
    "loops": (loops, 400, {"SALIVO_BACKEND": "kiln"}, 24),
    "cases": (cases, 500, {"SALIVO_BACKEND": "kiln"}, 12),
}


def seconds(comp, work, text, env):
    src = os.path.join(work, "t.sal")
    with open(src, "w", newline="\n") as f:
        f.write(HEAD + text + MAIN)
    e = dict(os.environ, SALIVO_SOURCE_FILE=src.replace("\\", "/"), SALIVO_BOOTSTRAP_OUTPUT=os.path.join(work, "t.out").replace("\\", "/"),
             SALIVO_STAGE3_DIR=os.path.join(ROOT, "compiler", "stage3").replace("\\", "/"),
             SALIVO_STD_DIR=os.path.join(ROOT, "std").replace("\\", "/"), **env)
    best = 1e9
    for _ in range(2):
        t = time.time()
        p = subprocess.run([comp], env=e, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=900)
        best = min(best, time.time() - t)
        if p.returncode:
            sys.exit("the program was refused: " + p.stdout.decode(errors="replace")[:500])
        if best > 20:
            break
    return best


def main():
    comp = os.environ.get("SALIVO_STAGE3_COMPILER") or os.path.join(ROOT, "build", "stage3.exe")
    names = []
    for a in sys.argv[1:]:
        if a.startswith("--comp="):
            comp = a[7:]
        else:
            names.append(a)
    comp = os.path.abspath(comp)
    bad = 0
    with tempfile.TemporaryDirectory() as work:
        for name, (gen, n, env, limit) in CASES.items():
            if names and name not in names:
                continue
            base = seconds(comp, work, gen(2), env)
            one = max(seconds(comp, work, gen(n), env) - base, 0.05)
            four = seconds(comp, work, gen(4 * n), env) - base
            ok = four < limit * one
            bad += not ok
            print("%s %s: %d parts %.2f s, %d parts %.2f s, %.1f times as long (limit %d)" % ("PASS" if ok else "FAIL", name, n, one, 4 * n, four, four / one, limit), flush=True)
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
