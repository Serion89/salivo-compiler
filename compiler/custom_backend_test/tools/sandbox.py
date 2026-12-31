# SPDX-License-Identifier: FSL-1.1-ALv2
"""Builds the test program compiler/custom_backend_test into build/custom_backend_test(.exe).

`sf build` loads only modules inside the package it builds, so this makes a package build/sandbox with links (junctions
on Windows) to compiler/stage3/native and to src/."""
import os
import shutil
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(HERE)))
SUFFIX = ".exe" if os.name == "nt" else ""
EXE = os.path.join(ROOT, "build", "custom_backend_test" + SUFFIX)


def link(to, at):
    if os.path.exists(at):
        return
    if os.name == "nt":
        subprocess.run(["cmd", "/c", "mklink", "/J", at, to], check=True, stdout=subprocess.DEVNULL)
    else:
        os.symlink(to, at)


def build():
    pkg = os.path.join(ROOT, "build", "sandbox")
    os.makedirs(os.path.join(pkg, "src"), exist_ok=True)
    link(os.path.join(ROOT, "compiler", "stage3", "native"), os.path.join(pkg, "native"))
    link(os.path.join(ROOT, "compiler", "custom_backend_test", "src"), os.path.join(pkg, "sbsrc"))
    shutil.copyfile(os.path.join(ROOT, "compiler", "custom_backend_test", "main.sal"), os.path.join(pkg, "src", "main.sal"))
    with open(os.path.join(pkg, "salivo.toml"), "w", encoding="utf-8") as f:
        f.write('[package]\nname = "sandbox"\nversion = "0.1.0"\nedition = "2026"\ntype = "bin"\n\n[dependencies]\n')
    out = os.path.join(pkg, "target", "debug", "sandbox" + SUFFIX)
    if os.path.exists(out):
        os.remove(out)
    b = subprocess.run(["sf", "build", "."], cwd=pkg, capture_output=True, text=True, encoding="utf-8", errors="replace")
    if b.returncode != 0 or not os.path.exists(out):
        sys.exit("sandbox build failed:\n" + b.stdout + b.stderr)
    shutil.copy2(out, EXE)
    return EXE


if __name__ == "__main__":
    print(build())
