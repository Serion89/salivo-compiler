# SPDX-License-Identifier: FSL-1.1-ALv2
"""Debugger gate (Linux): the call stack gdb shows at a crash of a Kiln-built executable.

    python compiler/custom_backend_test/tools/gdb_stack.py EXE --arch=x64|a64 [--expect=f1,f2,...] [--lines]

Runs EXE under gdb (`run`, then `bt`) in Docker image kiln-x64-gdb:1 (kiln-x64:1 plus `apk add gdb`).
An arm64 EXE runs under `qemu-aarch64 -g` (an emulated arm64 container has no ptrace) with
gdb-multiarch attached, in kiln-xa64-gdb:1 (kiln-x64-gdb:1 plus `apk add gdb-multiarch qemu-aarch64`).
On x64 Linux with gdb installed, an x64 EXE runs under that gdb, without Docker.
gdb unwinds with the .eh_frame CFI and names frames from .symtab / DWARF; --lines needs DWARF. Checks as dbg_stack.py does: consecutive frames named expect, from the
first frame named like expect[0]. Exit 0 when the checks pass.
"""
import os
import platform
import re
import shutil
import subprocess
import sys

FRAME = re.compile(r"^#(\d+)\s+(?:0x[0-9a-f]+ in )?(\S+) \(.*?\)(?: at (\S+):(\d+))?")


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    arch = next((a.split("=", 1)[1] for a in sys.argv if a.startswith("--arch=")), "x64")
    expect = next((a.split("=", 1)[1].split(",") for a in sys.argv if a.startswith("--expect=")), [])
    want_lines = "--lines" in sys.argv
    exe = os.path.abspath(args[0])
    d, name = os.path.split(exe)
    here = arch == "x64" and sys.platform == "linux" and platform.machine() == "x86_64" and shutil.which("gdb")
    if here:
        cmd = ["gdb", "-batch", "-nx", "-iex", "set debuginfod enabled off", "-ex", "run", "-ex", "bt", exe]
    elif arch == "x64":
        cmd = ["docker", "run", "--rm", "--platform", "linux/amd64", "-v", "%s:/w" % d, "-w", "/w", "kiln-x64-gdb:1",
               "gdb", "-batch", "-nx", "-ex", "run", "-ex", "bt", "./" + name]
    else:
        script = ("qemu-aarch64 -g 1234 ./%s & sleep 1; gdb-multiarch -batch -nx -ex 'set architecture aarch64' "
                  "-ex 'target remote :1234' -ex continue -ex bt ./%s; kill %%1 2>/dev/null; true") % (name, name)
        cmd = ["docker", "run", "--rm", "--platform", "linux/amd64", "-v", "%s:/w" % d, "-w", "/w", "kiln-xa64-gdb:1",
               "sh", "-c", script]
    p = subprocess.run(cmd, capture_output=True, text=True, timeout=600)
    text = p.stdout + p.stderr
    frames = []
    for line in text.splitlines():
        m = FRAME.match(line.strip())
        if m:
            frames.append((m.group(2), m.group(3), m.group(4)))
    sig = next((l for l in text.splitlines() if "signal" in l.lower()), "no signal line")
    print(sig.strip())
    for i, (fn, f, ln) in enumerate(frames):
        print("  #%-2d %s%s" % (i, fn, "  [%s:%s]" % (f, ln) if f else ""))
    bad = []
    if not frames:
        bad.append("gdb printed no frames:\n" + text[-1500:])
    base = next((i for i, fr in enumerate(frames) if expect and fr[0] == expect[0]), None)
    if expect and base is None and frames:
        bad.append("no frame is %s" % expect[0])
    for k, want in enumerate(expect if base is not None else []):
        i = base + k
        if i >= len(frames) or frames[i][0] != want:
            bad.append("frame %d is %s, expected %s" % (i, frames[i][0] if i < len(frames) else "missing", want))
        elif want_lines and not frames[i][2]:
            bad.append("frame %d (%s) has no source line" % (i, want))
    for b in bad:
        print("FAIL " + b)
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
