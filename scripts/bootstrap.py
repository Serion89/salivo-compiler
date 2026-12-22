#!/usr/bin/env python3
# SPDX-License-Identifier: FSL-1.1-ALv2
"""
Salivo Stage 35.4 — Self-Hosting Bootstrap Stage 3 Freeze Driver
Authoritative cross-platform bootstrap script.
"""

import os
import sys
import json
import shutil
import hashlib
import argparse
import subprocess
from pathlib import Path

def compute_sha256(file_path: Path) -> str:
    hasher = hashlib.sha256()
    with open(file_path, "rb") as f:
        while chunk := f.read(65536):
            hasher.update(chunk)
    return hasher.hexdigest().upper()

def main():
    # tools/sf/src/version.sal (SF_VERSION) comes from editors/vscode/package.json
    subprocess.run([sys.executable, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "scripts", "gen_sf_version.py")],
                   check=True, stdout=sys.stderr)  # stdout carries only the --json report
    parser = argparse.ArgumentParser(description="Salivo Stage-3 Compiler Bootstrap and Freeze Verification")
    parser.add_argument("--clean", action="store_true", help="Perform clean bootstrap, removing previous bootstrap artifacts")
    parser.add_argument("--verify", action="store_true", help="Verify existing bootstrap chain without rebuilding")
    parser.add_argument("--compare", action="store_true", help="Compare Bootstrap 1 and Bootstrap 2 compiler artifacts")
    parser.add_argument("--freeze", action="store_true", help="Enforce Stage-3 freeze gates, fail-closed on any discrepancy")
    parser.add_argument("--json", action="store_true", help="Output freeze verification report in JSON format")
    parser.add_argument("--out-dir", type=str, default=None, help="Custom output directory for bootstrap artifacts")
    parser.add_argument("--verbose", action="store_true", help="Verbose build and execution output")
    args = parser.parse_args()

    repo_root = Path(str(Path(__file__).resolve().parent.parent).replace('\\\\?\\', ''))

    # Enforce deterministic, reproducible build environment
    env = os.environ.copy()
    env["SALIVO_REPRODUCIBLE"] = "1"
    env["SOURCE_DATE_EPOCH"] = "1700000000"

    # Ensure LLVM / Clang is in PATH if installed in standard locations
    extra_llvm_paths = []
    if os.name == "nt":
        extra_llvm_paths.append(r"C:\Program Files\LLVM\bin")
    elif sys.platform == "darwin":
        extra_llvm_paths.extend(["/opt/homebrew/opt/llvm@16/bin", "/usr/local/opt/llvm@16/bin"])
    else:
        extra_llvm_paths.append("/usr/lib/llvm-16/bin")

    current_path = env.get("PATH", "")
    for p in extra_llvm_paths:
        if os.path.isdir(p) and p not in current_path:
            current_path = p + os.pathsep + current_path
    env["PATH"] = current_path

    # Locate sf binary if already built, otherwise fallback to cargo run
    sf_candidates = [
        repo_root / "target" / "release" / ("sf.exe" if os.name == "nt" else "sf"),
        repo_root / "target" / "debug" / ("sf.exe" if os.name == "nt" else "sf"),
        Path.home() / ".salivo" / "bin" / ("sf.exe" if os.name == "nt" else "sf"),
    ]
    sf_bin = None
    for cand in sf_candidates:
        if cand.exists():
            sf_bin = str(cand).replace('\\\\?\\', '')
            break

    if sf_bin:
        cmd = [sf_bin, "bootstrap"]
    else:
        cmd = ["cargo", "run", "-p", "salivo_cli", "--bin", "sf", "--", "bootstrap"]
    if args.clean:
        cmd.append("--clean")
    if args.verify:
        cmd.append("--verify")
    if args.compare:
        cmd.append("--compare")
    if args.freeze:
        cmd.append("--freeze")
    if args.json:
        cmd.append("--json")
    if args.out_dir:
        cmd.extend(["--out-dir", args.out_dir])

    res = subprocess.run(cmd, cwd=str(repo_root), env=env, capture_output=not args.verbose, text=True)

    if args.verbose or not args.json:
        if res.stdout:
            print(res.stdout)
        if res.stderr and res.returncode != 0:
            print(res.stderr, file=sys.stderr)
    else:
        if res.stdout:
            print(res.stdout)
        if res.stderr and res.returncode != 0:
            print(res.stderr, file=sys.stderr)

    sys.exit(res.returncode)

if __name__ == "__main__":
    main()
