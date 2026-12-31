# SPDX-License-Identifier: FSL-1.1-ALv2
"""kcWrites gate: every x64 golden encoding, kcWrites against the registers its asm text writes.

    python writes_gate.py [--no-build]

The expected mask comes from the operand text of golden_x64.txt (the clang-checked asm column): the first
operand when it is a general register, plus the implicit writes (mul/div: rax rdx, cqo: rdx, xchg/xadd:
both operands, cmpxchg: rax, mulx: two registers, call: the ABI's caller-saved registers). Forms kcWrites
does not classify (it returns 65535) are listed and allowed; a wrong non-65535 mask fails. So does an encoding that the
checker does not decode at all (SKIP) unless REFUSED names it: --certify would refuse a program that holds it.
"""
import os
import re
import subprocess
import sys
import tempfile

import sandbox

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(HERE)))

R64 = "rax rcx rdx rbx rsp rbp rsi rdi".split() + [f"r{i}" for i in range(8, 16)]
R32 = "eax ecx edx ebx esp ebp esi edi".split() + [f"r{i}d" for i in range(8, 16)]
R16 = "ax cx dx bx sp bp si di".split() + [f"r{i}w" for i in range(8, 16)]
R8 = "al cl dl bl spl bpl sil dil".split() + [f"r{i}b" for i in range(8, 16)]
REG = {}
for table in (R64, R32, R16, R8):
    for i, name in enumerate(table):
        REG[name] = i
REG.update({"ah": 0, "ch": 1, "dh": 2, "bh": 3})

NOWRITE = {"cmp", "test", "nop", "int3", "ud2", "mfence", "ret", "ucomiss", "ucomisd", "comiss", "comisd",
           "vzeroupper", "bt"}
# what the checker refuses on purpose: a jump through a register (certified builds have no jump tables), a call through memory
REFUSED = re.compile(r"jmp \w+$|call qword ptr ")
WIN_CALL = [0, 1, 2, 8, 9, 10, 11]
SYSV_CALL = WIN_CALL + [6, 7]


def mask(bits):
    m = 0
    for b in bits:
        m |= 1 << b
    return m


def operands(text):
    ops, depth, cur = [], 0, ""
    for ch in text:
        if ch == "[":
            depth += 1
        elif ch == "]":
            depth -= 1
        if ch == "," and depth == 0:
            ops.append(cur.strip())
            cur = ""
        else:
            cur += ch
    if cur.strip():
        ops.append(cur.strip())
    return ops


def reg_bit(op):
    return REG.get(op)


def expected(asm):
    """(win64, sysv) masks, or (-1, -1) for forms with no classified expectation."""
    text = re.sub(r"^lock\s+", "", asm)
    mn, _, rest = text.partition(" ")
    ops = operands(rest)
    if mn in NOWRITE or mn.startswith("j"):
        if mn == "jmp" and ops and reg_bit(ops[0]) is not None:
            return -1, -1
        return 0, 0
    if mn in ("push", "pop"):
        return -1, -1
    if mn == "call":
        return mask(WIN_CALL), mask(SYSV_CALL)
    if mn in ("cqo", "cdq"):
        return 4, 4
    if mn in ("mul", "div", "idiv") or (mn == "imul" and len(ops) == 1):
        byte = ops[0].startswith("byte") or ops[0] in R8
        m = 1 if byte else 5
        return m, m
    if mn in ("cpuid", "xgetbv"):
        m = 15 if mn == "cpuid" else 5
        return m, m
    bits = []
    if mn == "mulx":
        bits = [reg_bit(ops[0]), reg_bit(ops[1])]
    elif mn in ("xchg", "xadd"):
        bits = [reg_bit(o) for o in ops]
    elif mn == "cmpxchg":
        bits = [reg_bit(ops[0]), 0]
    elif ops:
        bits = [reg_bit(ops[0])]
    m = mask(b for b in bits if b is not None)
    return m, m


def main():
    if "--no-build" not in sys.argv:
        sandbox.build()
    rows = [l.rstrip("\n").split("\t") for l in open(os.path.join(HERE, "golden_x64.txt"), encoding="utf-8") if "\t" in l]
    lines = []
    for asm, hx in rows:
        w, s = expected(asm.strip())
        lines.append(f"{hx.strip()}\t{w}\t{s}\t{asm.strip()}")
    with tempfile.NamedTemporaryFile("w", suffix=".txt", delete=False, encoding="utf-8", newline="\n") as f:
        f.write("\n".join(lines) + "\n")
        path = f.name
    exe = os.path.join(ROOT, "build", "custom_backend_test" + (".exe" if os.name == "nt" else ""))
    r = subprocess.run([exe, "writes-table", path], capture_output=True, text=True)
    os.unlink(path)
    print(r.stdout.rstrip())
    unknown = [l for l in r.stdout.splitlines() if l.startswith("SKIP ") and not REFUSED.match(l[5:])]
    if unknown:
        print("%d encodings the checker does not know" % len(unknown))
    sys.exit(r.returncode or int(bool(unknown)))


if __name__ == "__main__":
    main()
