# SPDX-License-Identifier: FSL-1.1-ALv2
"""Instruction-bound tamper check: tampered objects, through `check-obj`.

    python insn_tamper.py

Builds a small constant-loop program, takes its object, and patches machine code in place:
  - the loop's `cmp rbx, 100` immediate raised by 10 (lowered to 50): the bound moves by 10 (-50) x the
    instructions per iteration;
  - `add rbx, 1` patched to `add rbx, 0`: the loop is unbounded (no positive constant step);
  - `jl` patched to `jmp` (the loop never exits) or `jg`: unbounded, no crash;
  - `jl` patched to `jle` (one more iteration) and to `jne` (same trip count as jl for step 1).
Each answer must be the expected one and check-obj must not crash.
"""
import os
import re
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(HERE)))
SALIVOC = os.environ.get("KILN_SALIVOC") or os.path.expanduser(r"~\.salivo\bin\salivoc.exe")
SANDBOX = os.path.join(ROOT, "build", "custom_backend_test.exe")
OBJDUMP = r"C:\Program Files\LLVM\bin\llvm-objdump.exe"

SRC = """module main;
func main() -> int {
    let mut s = 7;
    for (let mut i = 0; i < 100; i = i + 1) {
        s = (s * 31 + i) % 1000003;
    }
    return s & 127;
}
"""


def run(cmd, env=None):
    return subprocess.run(cmd, capture_output=True, text=True, env=env, timeout=300)


def insns_line(ll, obj):
    r = run([SANDBOX, "check-obj", ll, obj])
    lines = [l for l in r.stdout.splitlines() if l.startswith("INSNS") or l.startswith("CHECK-FAIL")]
    if r.returncode != 0 or not lines:
        raise SystemExit("check-obj failed on %s: rc %d\n%s%s" % (obj, r.returncode, r.stdout[-400:], r.stderr[-400:]))
    return lines[0]


def bound(line):
    m = re.match(r"INSNS main (\d+) ccalls (\d+)", line)
    return int(m.group(1)) if m else None


def loop_insns(obj):
    """Instructions from the jl's target to the jl, in main, from the disassembly of the object."""
    out = run([OBJDUMP, "-d", "--no-show-raw-insn", "-M", "intel", obj]).stdout
    rows, in_main = [], False
    for l in out.splitlines():
        if l.rstrip().endswith(">:"):
            in_main = "<main>:" in l
            continue
        m = re.match(r"\s*([0-9a-f]+):\s+(\S+)\s*(.*)", l)
        if in_main and m:
            rows.append((int(m.group(1), 16), m.group(2), m.group(3)))
    for a, op, rest in rows:
        if op == "jl":
            target = int(rest.split()[0], 16)
            return len([r for r in rows if target <= r[0] <= a])
    raise SystemExit("no jl in main")


def patch_at(path, index, new, out):
    data = bytearray(open(path, "rb").read())
    data[index:index + len(new)] = new
    open(out, "wb").write(bytes(data))


def main():
    with tempfile.TemporaryDirectory() as work:
        src = os.path.join(work, "t.sal")
        exe = os.path.join(work, "t.exe")
        open(src, "w").write(SRC)
        env = dict(os.environ, SALIVO_SOURCE_FILE=src, SALIVO_BOOTSTRAP_OUTPUT=exe,
                   SALIVO_STAGE3_DIR=os.path.join(ROOT, "compiler", "stage3"), SALIVO_STD_DIR=os.path.join(ROOT, "std"),
                   SALIVO_BACKEND="kiln")
        r = run([SALIVOC], env=env)
        ll = exe + ".ll"
        if not os.path.exists(ll):
            raise SystemExit("build failed: " + (r.stdout + r.stderr)[-400:])
        obj = os.path.join(work, "t.obj")
        run([SANDBOX, "ll-obj", ll, obj])
        base = bound(insns_line(ll, obj))
        per_iter = loop_insns(obj)
        print("baseline: main %d, %d instructions per iteration" % (base, per_iter))
        # `add rbx, 1; cmp rbx, 100; jl rel32` (Kiln's rotated counting loop)
        cmp_jl = bytes.fromhex("4883fb640f8c")
        add_cmp_jl = bytes.fromhex("4883c301") + cmp_jl
        data = open(obj, "rb").read()
        if data.count(cmp_jl) != 1 or data.count(add_cmp_jl) != 1:
            raise SystemExit("loop code not found in the object (%d, %d)" % (data.count(cmp_jl), data.count(add_cmp_jl)))
        at = data.index(add_cmp_jl)           # add rbx, 1
        cmp_at = at + 4                        # cmp rbx, imm8
        jcc_at = cmp_at + 4                    # 0F 8C rel32
        rel = int.from_bytes(data[jcc_at + 2:jcc_at + 6], "little", signed=True)
        ok = True

        def check(name, index, new, want):
            nonlocal ok
            p = os.path.join(work, re.sub(r"\W", "_", name) + ".obj")
            patch_at(obj, index, new, p)
            line = insns_line(ll, p)
            good = want(line)
            ok &= good
            print("%-24s %-62s %s" % (name, line[:62], "ok" if good else "WRONG"))

        check("cmp 100 -> 110", cmp_at + 3, bytes([110]), lambda l: bound(l) == base + 10 * per_iter)
        check("cmp 100 -> 50", cmp_at + 3, bytes([50]), lambda l: bound(l) == base - 50 * per_iter)
        check("add rbx,1 -> add rbx,0", at + 3, bytes([0]), lambda l: "unbounded" in l)
        # jmp rel32 is one byte shorter than jl rel32: the displacement grows by one, a nop fills the byte
        jmp = bytes([0xE9]) + (rel + 1).to_bytes(4, "little", signed=True) + bytes([0x90])
        check("jl -> jmp", jcc_at, jmp, lambda l: "unbounded" in l)
        check("jl -> jle", jcc_at + 1, bytes([0x8E]), lambda l: bound(l) == base + per_iter)
        check("jl -> jne", jcc_at + 1, bytes([0x85]), lambda l: bound(l) == base)
        check("jl -> jg", jcc_at + 1, bytes([0x8F]), lambda l: "unbounded" in l)
        sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
