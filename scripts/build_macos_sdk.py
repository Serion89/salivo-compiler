# SPDX-License-Identifier: FSL-1.1-ALv2
"""Builds dist/salivo-sdk-<version>-macos-arm64.tar.gz on Windows, without a Mac or Apple's SDK.

  python scripts/build_macos_sdk.py --tree SRC --salivoc FROZEN.exe --sf SF.exe --zig ZIG_DIR [--doctor macless.exe]

Kiln cross-links the compiler and every tool against zig's libSystem.tbd; zig cc compiles the C runtime objects.
SRC must have LF line endings (git -c core.autocrlf=false archive), or install.sh does not run on a Mac.
Nothing here runs the result: that takes a real Mac.
"""
import argparse, glob, importlib.util, os, re, shutil, subprocess, sys, tarfile

ap = argparse.ArgumentParser()
for a in ("--tree", "--salivoc", "--sf", "--zig"):
    ap.add_argument(a, required=True)
ap.add_argument("--doctor")
args = ap.parse_args()
tree, salivoc, sf, zigdir = (os.path.abspath(p).replace("\\", "/") for p in (args.tree, args.salivoc, args.sf, args.zig))
zig = zigdir + "/zig.exe"
if b"\r\n" in open(tree + "/sdk/install.sh", "rb").read():
    sys.exit("install.sh has CRLF line endings: export the tree with core.autocrlf=false")

spec = importlib.util.spec_from_file_location("build_sdk", tree + "/scripts/build_sdk.py")
bs = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bs)
work = tree + "/target/macos"
os.makedirs(work + "/sysroot", exist_ok=True)
shutil.copy(zigdir + "/lib/libc/darwin/libSystem.tbd", work + "/sysroot/libSystem.B.tbd")

ZIG_CC = [zig, "cc", "-target", "aarch64-macos.13.0", "-fno-sanitize=all", "-fno-stack-protector", "-g0", "-w",
          "-ffunction-sections", "-fdata-sections"]
CLASHES = ("rtpanic salivo_alloc salivo_alloc_zeroed salivo_deallocate salivo_get_active_allocations "
           "salivo_is_allocated salivo_reallocate salivo_string_new salivo_system").split()


def runtime_objects(s3, _salivoc=None):
    """The eight objects of runtimeObjects() in backend.sal, with its flags."""
    out = os.path.join(s3, "target")
    os.makedirs(out, exist_ok=True)
    flags = ["-O2", "-fno-strict-aliasing", "-DSALIVO_RT_MODULES"] + ["-D%s=salivo_crt_%s" % (n, n) for n in CLASHES]
    src = os.path.join(s3, "crates", "salivo_backend", "src")
    todo = [(os.path.join(src, "salivo_%s_runtime.c" % m), "stage3_%s_runtime.o" % m)
            for m in ("task", "net", "sqlite", "aio", "db", "sys")]
    todo += [(os.path.join(src, "sqlite3.c"), "stage3_sqlite3.o"),
             (os.path.join(s3, "compiler", "stage3", "runtime_shims.c"), "stage3_runtime_shims.o")]
    for c, o in todo:
        bs.run(ZIG_CC + flags + ["-c", c, "-o", os.path.join(out, o)])


def rust_runtime_objects(rt_dir):
    out = os.path.join(rt_dir, "aarch64-macos")
    os.makedirs(out, exist_ok=True)
    for name in bs.RUST_RUNTIMES:
        bs.run(ZIG_CC + ["-O3", "-fPIC"] + (["-DSQLITE_THREADSAFE=1"] if "sqlite" in name else []) +
               ["-c", os.path.join(tree, "crates", "salivo_backend", "src", name + ".c"), "-o", os.path.join(out, name + ".o")])


# the runtime objects the cross links use, in the layout Stage 3 expects of an SDK (objects, no C sources)
s3 = work + "/stage3"
os.makedirs(s3 + "/crates/salivo_backend/src", exist_ok=True)
# the compiler's own sources for its self-build; without runtime_shims.c Stage 3 uses the prebuilt objects as they are
shutil.copytree(tree + "/compiler/stage3", s3 + "/compiler/stage3", dirs_exist_ok=True,
                ignore=shutil.ignore_patterns("runtime_shims.c"))
for f in glob.glob(tree + "/crates/salivo_backend/src/*.def"):
    shutil.copy(f, s3 + "/crates/salivo_backend/src")
runtime_objects(tree)
for f in glob.glob(tree + "/target/stage3_*.o"):
    os.makedirs(s3 + "/target", exist_ok=True)
    shutil.copy(f, s3 + "/target")
    os.remove(f)

cross = dict(os.environ, SALIVO_BACKEND="kiln", SALIVO_TARGET_OS="macos", SALIVO_TARGET_TRIPLE="arm64-apple-macosx13.0.0",
             SALIVO_SYSROOT=work + "/sysroot", SALIVO_STAGE3_COMPILER=salivoc, SALIVO_STAGE3_DIR=s3 + "/compiler/stage3",
             SALIVO_STD_DIR=tree + "/std", SALIVO_STD_PATH=tree + "/std")
mac_salivoc = work + "/salivoc"
# the compiler builds itself for the Mac; memcap.py because a runaway self-build can take the machine down
bs.run([sys.executable, tree + "/scripts/memcap.py", "5", salivoc],
       env=dict(cross, SALIVO_BOOTSTRAP_SELF=salivoc, SALIVO_BOOTSTRAP_OUTPUT=mac_salivoc, SALIVO_OPT="1"), cwd=tree)
print("cross-built salivoc", bs.sha256_file(mac_salivoc))


def salivo_tools(_builder, _salivoc, staging):
    hashes = {}
    os.makedirs(staging, exist_ok=True)
    for t in bs.TOOLS:
        # sf keeps a built tool while its sources are unchanged, also when the runtime objects are new
        shutil.rmtree(tree + "/tools/%s/target" % t, ignore_errors=True)
        bs.run([sf, "build", "--native=false", tree + "/tools/" + t], env=cross)
        dst = os.path.join(staging, t)
        shutil.copy(tree + "/tools/%s/target/debug/%s.exe" % (t, t), dst)   # sf names it for its host
        hashes[t] = bs.sha256_file(dst)
        print("cross-built", t, hashes[t])
    return hashes


bs.WINDOWS, bs.EXE = False, ""
bs.PLATFORM = "macos-arm64"
bs.NAME = "salivo-sdk-%s-macos-arm64" % bs.VERSION
bs.STAGE = os.path.join(bs.DIST, bs.NAME)
bs.build_salivo_tools, bs.prebuild_runtime_objects, bs.prebuild_rust_runtime_objects = salivo_tools, runtime_objects, rust_runtime_objects
os.environ["SALIVO_STAGE3_COMPILER"] = mac_salivoc
archive, _ = bs.build(salivo_tools=True, builder_sf=sf)

# runtime functions a macOS tool may hold although they only return "unsupported": the memory cap is a Windows job object
STUBS_ALLOWED = {"salivo_sys_mem_cap"}


def stubs(f):
    """The functions of f whose whole body returns a negative constant. The linker drops what a program does not call, so
    each one left is a call that can only fail (1.2.31: sf could not start any program on a Mac)."""
    out, name, body = [], None, []
    for l in bs.run([os.path.join(bs.LLVM_BIN, "llvm-objdump.exe"), "-d", "--no-show-raw-insn", "--no-leading-addr", f]).splitlines() + ["<end>:"]:
        m = re.match(r"(?:[0-9a-f]+ )?<_?(.+)>:$", l)
        if m:
            if name and 1 < len(body) <= 3 and body[-1] == "ret" and any(re.match(r"mov\s+[xw]0, #-", b) for b in body):
                out.append(name)
            name, body = m.group(1), []
        elif l.strip():
            body.append(l.split(";")[0].strip())
    return out


tools = [os.path.join(bs.STAGE, "bin", t) for t in bs.TOOLS + ("salivoc",)]
tbd = set(re.findall(r"[_$A-Za-z][\w$.]*", open(work + "/sysroot/libSystem.B.tbd").read()))
for f in tools:
    if open(f, "rb").read(4) != b"\xcf\xfa\xed\xfe":
        sys.exit("%s is not a 64-bit Mach-O file" % f)
    names = [l.split()[-1] for l in bs.run([os.path.join(bs.LLVM_BIN, "llvm-nm.exe"), "-u", f]).splitlines() if l.strip()]
    missing = [n for n in names if n not in tbd]
    if missing or not names:
        sys.exit("%s imports symbols libSystem does not have: %s" % (f, missing or "none listed"))
    dead = sorted(set(stubs(f)) - STUBS_ALLOWED)
    if dead:
        sys.exit("%s calls runtime functions that macOS does not have: %s" % (f, dead))
    if args.doctor:
        out = bs.run([args.doctor, "doctor", f, "--targets", "arm64", "--min-macos", "13.0"])
        if "result: PASS" not in out:
            sys.exit(out)
    print("ok", os.path.basename(f), len(names), "imports")


def mode(ti):
    """Windows has no executable bit: set it here for bin/ and the shell scripts."""
    rel = ti.name.split("/", 1)[-1]
    ti.mode = 0o755 if ti.isdir() or rel.startswith("bin/") or rel.endswith(".sh") else 0o644
    ti.uid = ti.gid = 0
    ti.uname = ti.gname = ""
    return ti


with tarfile.open(archive, "w:gz") as t:
    t.add(bs.STAGE, arcname=bs.NAME, filter=mode)
print("built", archive, "%.1f MB" % (os.path.getsize(archive) / 2**20), bs.sha256_file(archive))
