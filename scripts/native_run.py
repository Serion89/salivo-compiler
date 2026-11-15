# SPDX-License-Identifier: FSL-1.1-Apache-2.0
"""Run a native-backend binary for its target and pass through stdout, stderr and the exit code.

    python scripts/native_run.py <binary> [--target x86_64-windows|aarch64-linux|x86_64-linux] [args...]

Windows binaries run directly. Linux binaries run in an Alpine container through Docker Desktop
(QEMU user-mode emulation for arm64), with the binary's folder mounted read-only at /w.
"""
import os
import subprocess
import sys

PLATFORMS = {"aarch64-linux": "linux/arm64", "x86_64-linux": "linux/amd64"}
IMAGE = "alpine:3.20"


def guess_target(path):
    with open(path, "rb") as f:
        head = f.read(20)
    if head[:2] == b"MZ":
        return "x86_64-windows"
    if head[:4] == b"\x7fELF":
        machine = int.from_bytes(head[18:20], "little")
        return {183: "aarch64-linux", 62: "x86_64-linux"}.get(machine, "unknown")
    return "unknown"


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    path = os.path.abspath(sys.argv[1])
    rest = sys.argv[2:]
    target = None
    if rest[:1] == ["--target"]:
        target, rest = rest[1], rest[2:]
    target = target or guess_target(path)
    if target == "x86_64-windows":
        cmd = [path, *rest]
    elif target in PLATFORMS:
        folder, name = os.path.split(path)
        cmd = ["docker", "run", "--rm", "--platform", PLATFORMS[target], "-v", f"{folder}:/w:ro",
               IMAGE, f"/w/{name}", *rest]
    else:
        sys.exit(f"native_run: unknown target for {path}")
    sys.exit(subprocess.run(cmd).returncode)


if __name__ == "__main__":
    main()
