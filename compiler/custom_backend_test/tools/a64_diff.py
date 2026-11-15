# SPDX-License-Identifier: FSL-1.1-Apache-2.0
"""Linux oracle: Kiln's Linux code must behave like clang's build of the same IR.

    python compiler/custom_backend_test/tools/a64_diff.py [--arch=x64] [--no-build] [files.sal ...]

--arch=a64 (default): AArch64, Docker image kiln-a64:1 (alpine arm64 under QEMU).
--link=kiln: the candidate is linked on this host by Kiln's ELF linker (`link-elf`, static musl) from
the sysroot files in target/<arch>/sysroot (crt1.o crti.o crtn.o libc.a libgcc.a libucontext.a
libssp_nonshared.a, copied out of the image) instead of by clang in the image.
--arch=x64: x86-64 System V, Docker image kiln-x64:1 (alpine amd64). Both images are alpine:3.20 plus
`apk add clang lld musl-dev gcc linux-headers libucontext-dev`.

1. Stage 3 emits each program's LLVM IR for <arch>-unknown-linux-musl (its own link step fails on
   this Windows host; only the .ll is used).
2. `custom_backend_test ll-obj-a64` / `ll-obj-x64-elf` lowers it to LIR and writes an ELF object.
3. In the Docker image, the reference is clang -O0 on the .ll and the candidate is our object; both
   link statically with the runtime objects in target/<arch> (built there on first use) and run
   twice / once.
4. stdout and exit code must match; references that differ between two runs are NONDET.
"""
import glob
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(HERE)))
sys.path.insert(0, HERE)
from ll_diff import EXE, SALIVOC, run  # noqa: E402

ARCH = "x64" if "--arch=x64" in sys.argv else "a64"
TRIPLE = {"a64": "aarch64-unknown-linux-musl", "x64": "x86_64-unknown-linux-musl"}[ARCH]
PLATFORM = {"a64": "linux/arm64", "x64": "linux/amd64"}[ARCH]
IMAGE = "kiln-%s:1" % ARCH
LOWER = {"a64": "ll-obj-a64", "x64": "ll-obj-x64-elf"}[ARCH]
KILN_LINK = "--link=kiln" in sys.argv
WORK = os.path.join(ROOT, "target", ARCH, "work")
RT = ["stage3_%s_runtime.o" % n for n in ["task", "net", "sqlite", "aio", "db", "sys"]] + ["stage3_sqlite3.o", "stage3_runtime_shims.o"]

# The runtime objects, with the same renames and flags as runtimeObjects() in backend.sal
BUILD_RT = r"""
D=""
for n in rtpanic salivo_alloc salivo_alloc_zeroed salivo_deallocate salivo_get_active_allocations salivo_is_allocated salivo_reallocate salivo_string_new salivo_system; do D="$D -D$n=salivo_crt_$n"; done
F="-O2 -w -fno-strict-aliasing -ffunction-sections -fdata-sections $D"
S=/w/crates/salivo_backend/src
cd /w/target/%s
for n in task net sqlite aio db sys; do [ -f stage3_${n}_runtime.o ] || clang $F -c $S/salivo_${n}_runtime.c -o stage3_${n}_runtime.o; done
[ -f stage3_sqlite3.o ] || clang $F -c $S/sqlite3.c -o stage3_sqlite3.o
[ -f stage3_runtime_shims.o ] || clang $F -c /w/compiler/stage3/runtime_shims.c -o stage3_runtime_shims.o
""" % ARCH

SCRIPT = BUILD_RT + r"""
cd /w/target/%s/work
O="%s"
for n in $(cat names.txt); do
  rm -f $n.ref $n.kiln $n.r1 $n.r2 $n.k
  clang -O0 -static -fuse-ld=lld -Wno-override-module $n.ll $O -lpthread -lm -lucontext -o $n.ref 2> $n.ref.err || { echo LINKREF > $n.k; continue; }
  if [ -f $n.pre ]; then cp $n.pre $n.kiln; chmod +x $n.kiln; else
  clang -static -fuse-ld=lld $n.o $O -lpthread -lm -lucontext -o $n.kiln 2> $n.kiln.err || { echo LINKKILN > $n.k; continue; }; fi
  timeout 120 ./$n.ref > $n.r1 2>/dev/null; echo "EXIT $?" >> $n.r1
  timeout 120 ./$n.ref > $n.r2 2>/dev/null; echo "EXIT $?" >> $n.r2
  timeout 120 ./$n.kiln > $n.k 2>/dev/null; echo "EXIT $?" >> $n.k
done
""" % (ARCH, " ".join("/w/target/%s/%s" % (ARCH, o) for o in RT))


def read(path):
    try:
        return open(path, "rb").read().decode("utf-8", "replace").replace("\r\n", "\n")
    except OSError:
        return None


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    if "--no-build" not in sys.argv:
        b = run(["sf", "build", "compiler/custom_backend_test", "--compiler", "rust"], cwd=ROOT, timeout=600)
        if b[0] != 0:
            sys.exit("sandbox build failed:\n" + b[1] + b[2])
    files = args or sorted(glob.glob(os.path.join(ROOT, "tests", "*.sal")) + glob.glob(os.path.join(ROOT, "tests", "integration", "*.sal")))
    os.makedirs(WORK, exist_ok=True)
    counts = {}
    names = []
    for src in files:
        name = os.path.splitext(os.path.basename(src))[0]
        out = os.path.join(WORK, name)
        for ext in ("", ".ll", ".o"):
            if os.path.exists(out + ext):
                os.remove(out + ext)
        env = dict(os.environ, SALIVO_SOURCE_FILE=os.path.abspath(src), SALIVO_BOOTSTRAP_OUTPUT=out,
                   SALIVO_STAGE3_DIR=os.path.join(ROOT, "compiler", "stage3"), SALIVO_STD_DIR=os.path.join(ROOT, "std"),
                   SALIVO_OPT="0", SALIVO_TARGET_OS="linux", SALIVO_TARGET_TRIPLE=TRIPLE)
        run([SALIVOC], env=env, timeout=300)
        if not os.path.exists(out + ".ll"):
            counts["SKIP"] = counts.get("SKIP", 0) + 1
            continue
        code, o, e = run([EXE, LOWER, out + ".ll", out + ".o"], timeout=300)
        if code != 0:
            counts["LOWER"] = counts.get("LOWER", 0) + 1
            print("LOWER  %s %s" % (os.path.relpath(src, ROOT), o.strip()[:300]))
            continue
        if os.path.exists(out + ".pre"):
            os.remove(out + ".pre")
        if KILN_LINK:
            sysroot = os.path.join(ROOT, "target", ARCH, "sysroot")
            rt = [os.path.join(ROOT, "target", ARCH, o2) for o2 in RT]
            code, o, e = run([EXE, "link-elf", out + ".pre", "--arch", ARCH, "-L", sysroot, out + ".o"] + rt, timeout=300)
            if code != 0:
                counts["LINKKILN"] = counts.get("LINKKILN", 0) + 1
                print("LINKKILN %s %s" % (os.path.relpath(src, ROOT), o.strip()[:300]))
                continue
        names.append(name)
    open(os.path.join(WORK, "names.txt"), "w", newline="\n").write("\n".join(names) + "\n")
    open(os.path.join(WORK, "run.sh"), "w", newline="\n").write(SCRIPT)
    env = dict(os.environ, MSYS_NO_PATHCONV="1")
    r = subprocess.run(["docker", "run", "--rm", "--platform", PLATFORM, "-v", ROOT + ":/w", IMAGE, "sh", "/w/target/%s/work/run.sh" % ARCH],
                       capture_output=True, env=env)
    if r.returncode != 0:
        print(r.stdout.decode("utf-8", "replace")[-2000:], r.stderr.decode("utf-8", "replace")[-2000:])
    for name in names:
        base = os.path.join(WORK, name)
        k = read(base + ".k")
        r1, r2 = read(base + ".r1"), read(base + ".r2")
        if k is None:
            status, detail = "RUN", "no result"
        elif k.strip() in ("LINKREF", "LINKKILN"):
            status = k.strip()
            err = read(base + (".ref.err" if status == "LINKREF" else ".kiln.err")) or ""
            detail = err.strip()[:400]
        elif r1 != r2:
            status, detail = "NONDET", ""
        elif k != r1:
            status, detail = "DIFF", "%r vs %r" % (k[-200:], r1[-200:])
        else:
            status, detail = "OK", ""
        counts[status] = counts.get(status, 0) + 1
        if status not in ("OK",):
            print("%-8s %s %s" % (status, name, detail))
    print(ARCH + "_diff: " + ", ".join("%s %d" % kv for kv in sorted(counts.items())))
    bad = sum(v for k, v in counts.items() if k not in ("OK", "SKIP", "NONDET", "LINKREF"))
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
