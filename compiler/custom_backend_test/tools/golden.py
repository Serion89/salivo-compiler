# SPDX-License-Identifier: FSL-1.1-Apache-2.0
"""Encoder golden tests.

    python golden.py gen   x64|a64   assemble the asm column with clang (dev only) and write golden_<isa>.txt
    python golden.py check x64|a64   compare the Salivo encoder output with golden_<isa>.txt (no clang)

The Salivo test program prints "<asm>\t<hex>" per instruction. Each instruction is assembled in its
own section so the reference bytes line up one to one.
"""
import os
import re
import struct
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(HERE)))
CLANG = r"C:\Program Files\LLVM\bin\clang.exe" if os.name == "nt" else "clang"
TARGETS = {"x64": ("x86_64-linux-gnu", ".intel_syntax noprefix\n", []),
           "a64": ("aarch64-linux-gnu", "", ["-march=armv8.1-a"])}


def salivo_output(isa):
    b = subprocess.run(["sf", "build", "compiler/custom_backend_test", "--compiler", "rust"], cwd=ROOT, capture_output=True, text=True)
    if b.returncode != 0:
        sys.exit("sandbox build failed:\n" + b.stdout + b.stderr)
    exe = os.path.join(ROOT, "build", "custom_backend_test" + (".exe" if os.name == "nt" else ""))
    out = subprocess.run([exe, f"enc-{isa}"], capture_output=True, text=True)
    if out.returncode != 0:
        sys.exit(f"enc-{isa} failed:\n{out.stdout}\n{out.stderr}")
    rows = [line.split("\t") for line in out.stdout.splitlines() if "\t" in line]
    return [(a.strip(), h.strip()) for a, h in rows]


def elf_sections(data):
    """Section name -> bytes for an ELF64 little-endian object."""
    shoff, = struct.unpack_from("<Q", data, 0x28)
    shentsize, shnum, shstrndx = struct.unpack_from("<HHH", data, 0x3A)
    heads = [struct.unpack_from("<IIQQQQIIQQ", data, shoff + i * shentsize) for i in range(shnum)]
    strtab = heads[shstrndx]
    names = data[strtab[4]:strtab[4] + strtab[5]]
    result = {}
    for h in heads:
        name = names[h[0]:names.index(b"\0", h[0])].decode()
        result[name] = data[h[4]:h[4] + h[5]]
    return result


def reference(isa, rows):
    triple, prologue, flags = TARGETS[isa]
    # "." (current location) becomes a label at the instruction start, which Intel syntax accepts
    src = prologue + "".join(f'.section .t{i},"ax",@progbits\nLh{i}:\n'
                             + re.sub(r"(?<=\s)\.(?=[+-])", f"Lh{i}", asm) + "\n"
                             for i, (asm, _) in enumerate(rows))
    with tempfile.TemporaryDirectory() as tmp:
        s, o = os.path.join(tmp, "t.s"), os.path.join(tmp, "t.o")
        open(s, "w").write(src)
        r = subprocess.run([CLANG, f"--target={triple}", *flags, "-c", s, "-o", o], capture_output=True, text=True)
        if r.returncode != 0:
            sys.exit("reference assembler rejected the asm:\n" + r.stderr[:4000])
        secs = elf_sections(open(o, "rb").read())
    return [secs[f".t{i}"].hex() for i in range(len(rows))]


def main():
    mode, isa = sys.argv[1], sys.argv[2]
    rows = salivo_output(isa)
    golden_path = os.path.join(HERE, f"golden_{isa}.txt")
    if mode == "gen":
        ref = reference(isa, rows)
        open(golden_path, "w").write("".join(f"{a}\t{h}\n" for (a, _), h in zip(rows, ref)))
        golden = list(zip([a for a, _ in rows], ref))
    else:
        golden = [tuple(l.rstrip("\n").split("\t")) for l in open(golden_path)]
    bad = [(a, h, g) for (a, h), (ga, g) in zip(rows, golden) if h != g or a != ga]
    if len(rows) != len(golden):
        bad.append(("<count>", str(len(rows)), str(len(golden))))
    for a, h, g in bad[:40]:
        print(f"MISMATCH {a!r}: ours {h} reference {g}")
    print(f"{isa}: {len(rows) - len(bad)}/{len(rows)} match")
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
