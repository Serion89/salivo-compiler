#!/usr/bin/env python3
"""Compiles and runs every example of the documentation: each ```salivo block with a `main` in the pages named below.

    python3 tests/docs/run.py --comp=PATH [--backend=llvm|kiln|both] [page ...]
"""
import os
import re
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
PAGES = ["docs/STD_CRYPTO.md", "docs/STD_TLS.md", "docs/STD_GUARANTEES.md"]
comp, backends, pages = os.environ.get("SALIVO_STAGE3_COMPILER", ""), ["llvm", "kiln"], []
for a in sys.argv[1:]:
    if a.startswith("--comp="):
        comp = os.path.abspath(a[7:])
    elif a.startswith("--backend="):
        backends = ["llvm", "kiln"] if a[10:] == "both" else [a[10:]]
    else:
        pages.append(a)
failed = count = 0
with tempfile.TemporaryDirectory(prefix="salivo_docs_") as d:
    for page in pages or PAGES:
        with open(os.path.join(ROOT, page), encoding="utf-8") as f:
            text = f.read()
        for m in re.finditer(r"^```salivo\n(.*?)^```", text, re.M | re.S):
            if "func main(" not in m.group(1):
                continue
            where = "%s:%d" % (page, text.count("\n", 0, m.start()) + 1)
            src, exe = os.path.join(d, "example.sal"), os.path.join(d, "example.exe")
            with open(src, "w", encoding="utf-8", newline="\n") as f:
                f.write(m.group(1) if m.group(1).startswith("module") else "module example;\n" + m.group(1))
            for b in backends:
                count += 1
                if os.path.exists(exe):
                    os.remove(exe)
                env = dict(os.environ, SALIVO_BACKEND=b, SALIVO_SOURCE_FILE=src, SALIVO_BOOTSTRAP_OUTPUT=exe,
                           SALIVO_STAGE3_DIR=os.path.join(ROOT, "compiler", "stage3"), SALIVO_STD_DIR=os.path.join(ROOT, "std"))
                c = subprocess.run([comp], env=env, capture_output=True, text=True, errors="replace")
                good, why = os.path.exists(exe), c.stdout + c.stderr
                if good:
                    r = subprocess.run([exe], cwd=d, capture_output=True, text=True, errors="replace", timeout=60)
                    good, why = r.returncode == 0, r.stdout + r.stderr + "exit %d" % r.returncode
                print("%s %s [%s]" % ("PASS" if good else "FAIL", where, b))
                if not good:
                    failed += 1
                    print("    " + why.strip()[-1000:].replace("\n", "\n    "))
print("%d examples, %d failed" % (count, failed))
sys.exit(1 if failed or not count else 0)
