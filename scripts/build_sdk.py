# SPDX-License-Identifier: FSL-1.1-ALv2
"""Builds the distributable Salivo SDK for the host platform: dist/salivo-sdk-<version>-<platform>.zip on
Windows (with "Salivo Setup.exe" and install.ps1), .tar.gz on Linux and macOS (with install.sh).

Stages the release binaries (sf and tools from target/release, the frozen Stage 3 compiler from
target/bootstrap), LLVM-C.dll on Windows, the standard library, the Stage 3 runtime as prebuilt objects
(native and wasm32; no runtime C sources are shipped, only the .def ABI tables Stage 3 reads), the VS Code
extension (.vsix), the logo and the installer, then archives it.

Prerequisites: `cargo build --release` and `sf bootstrap --clean --freeze` have run, and the extension
was packaged (`npx @vscode/vsce package --no-dependencies` in editors/vscode).

  python scripts/build_sdk.py            build the SDK archive
  python scripts/build_sdk.py --verify   also install it into a scratch home and build a program with it
"""
import glob, json, os, platform, re, shutil, subprocess, sys, tarfile, tempfile, zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WINDOWS = os.name == "nt"
EXE = ".exe" if WINDOWS else ""
LLVM_BIN = r"C:\Program Files\LLVM\bin"
VERSION = json.load(open(os.path.join(ROOT, "editors", "vscode", "package.json")))["version"]
ARCH = {"amd64": "x64", "x86_64": "x64", "arm64": "arm64", "aarch64": "arm64"}.get(platform.machine().lower(), platform.machine().lower())
PLATFORM = {"win32": "windows", "darwin": "macos"}.get(sys.platform, "linux") + "-" + ARCH
NAME = "salivo-sdk-%s-%s" % (VERSION, PLATFORM)
DIST = os.path.join(ROOT, "dist")
STAGE = os.path.join(DIST, NAME)
TOOLS = ("sf", "spm", "salivofmt", "salivolint", "salivodoc", "salivo-lsp")


def copy(src, dst):
    os.makedirs(os.path.dirname(dst), exist_ok=True)
    shutil.copy2(src, dst)


def run(cmd, **kw):
    r = subprocess.run(cmd, capture_output=True, text=True, **kw)
    if r.returncode != 0:
        sys.exit("command failed: %s\n%s%s" % (cmd, r.stdout, r.stderr))
    return r.stdout


def build():
    if os.path.exists(STAGE):
        shutil.rmtree(STAGE)
    os.makedirs(STAGE)

    # Binaries: the tools, the frozen Stage 3 compiler as salivoc, and on Windows the LLVM library sf was built against
    for t in TOOLS:
        copy(os.path.join(ROOT, "target", "release", t + EXE), os.path.join(STAGE, "bin", t + EXE))
    if sys.platform.startswith("linux") and "libLLVM" in run(["ldd", os.path.join(STAGE, "bin", "sf")]):
        sys.exit("sf links libLLVM dynamically, which users do not have: build with SALIVO_LLVM_STATIC=1 cargo build --release")
    # Ubuntu 22.04 has glibc 2.35; a newer symbol version stops every tool there with "GLIBC_2.36 not found"
    if sys.platform.startswith("linux"):
        for t in TOOLS:
            data = open(os.path.join(STAGE, "bin", t), "rb").read()
            newest = max([int(v) for v in re.findall(rb"GLIBC_2\.(\d+)", data)] or [0])
            if newest > 35:
                sys.exit("%s needs glibc 2.%d (Ubuntu 22.04 has 2.35): build in scripts/docker/Dockerfile.linux-sdk" % (t, newest))
    copy(os.path.join(ROOT, "target", "bootstrap", "salivoc_gen2" + EXE), os.path.join(STAGE, "bin", "salivoc" + EXE))
    if WINDOWS:
        copy(os.path.join(LLVM_BIN, "LLVM-C.dll"), os.path.join(STAGE, "bin", "LLVM-C.dll"))

    shutil.copytree(os.path.join(ROOT, "std"), os.path.join(STAGE, "std"))

    # Stage 3 runtime: the layout Stage 3 expects below its SALIVO_STAGE3_DIR (compiler/stage3 + crates/...).
    # The objects are compiled from a scratch copy of the sources; only the objects and the .def ABI tables ship.
    s3 = os.path.join(STAGE, "stage3")
    src3 = tempfile.mkdtemp(prefix="salivo-sdk-src-")
    copy(os.path.join(ROOT, "compiler", "stage3", "runtime_shims.c"), os.path.join(src3, "compiler", "stage3", "runtime_shims.c"))
    for pat in ("*.c", "*.h", "*.inc", "*.def"):
        for f in glob.glob(os.path.join(ROOT, "crates", "salivo_backend", "src", pat)):
            copy(f, os.path.join(src3, "crates", "salivo_backend", "src", os.path.basename(f)))
    prebuild_runtime_objects(src3)
    prebuild_wasm_runtime_objects(src3)
    for f in glob.glob(os.path.join(src3, "target", "stage3_*.o")):
        copy(f, os.path.join(s3, "target", os.path.basename(f)))
    for f in glob.glob(os.path.join(src3, "crates", "salivo_backend", "src", "*.def")):
        copy(f, os.path.join(s3, "crates", "salivo_backend", "src", os.path.basename(f)))
    os.makedirs(os.path.join(s3, "compiler", "stage3"), exist_ok=True)
    with open(os.path.join(s3, "compiler", "stage3", "README.txt"), "w") as fh:
        fh.write("Stage 3 compiler directory (SALIVO_STAGE3_DIR). The runtime is prebuilt in ../../target.\n")
    shutil.rmtree(src3, ignore_errors=True)
    prebuild_rust_runtime_objects(os.path.join(STAGE, "lib", "salivo", "rt"))

    vsix = os.path.join(ROOT, "editors", "vscode", "salivo-%s.vsix" % VERSION)
    if not os.path.exists(vsix):
        sys.exit("missing %s: package the extension first" % vsix)
    copy(vsix, os.path.join(STAGE, "vscode", os.path.basename(vsix)))

    installers = ("install.ps1", "uninstall.ps1", "install.sh", "uninstall.sh")
    files = [("assets/salivo.ico", "assets/salivo.ico"), ("salivo_logo.png", "assets/salivo_logo.png"),
             ("assets/logo.svg", "assets/logo.svg"), ("salivo_logo.png", "salivo_logo.png"),
             ("sdk/README.md", "README.md"), ("LICENSE", "LICENSE"), ("THIRD_PARTY_NOTICES.txt", "THIRD_PARTY_NOTICES.txt"), ("hello.sal", "examples/hello.sal"),
             # wasm32 hosts: Node (Stage 37.1) and the browser bridge for salivo.std.browser / salivo.std.ui (37.2/37.3)
             ("scripts/wasm_host.mjs", "web/wasm_host.mjs"), ("scripts/salivo_browser.mjs", "web/salivo_browser.mjs"),
             ("scripts/browser_e2e.mjs", "web/browser_e2e.mjs")]
    for f, dst in files + [("sdk/" + i, i) for i in installers]:
        copy(os.path.join(ROOT, f), os.path.join(STAGE, dst))
    for book in ("SALIVO_BOOK.pdf", "SALIVO_BOOK.html"):
        if os.path.exists(os.path.join(ROOT, book)):
            copy(os.path.join(ROOT, book), os.path.join(STAGE, "docs", book))

    leaked = [os.path.relpath(os.path.join(d, f), STAGE) for d, _, fs in os.walk(STAGE) for f in fs
              if os.path.splitext(f)[1] in (".c", ".h", ".inc", ".rs")]
    if leaked:
        sys.exit("refusing to package source files: %s" % leaked)

    if WINDOWS:
        build_launcher(os.path.join(STAGE, "Salivo Setup.exe"))
        archive = os.path.join(DIST, NAME + ".zip")
        if os.path.exists(archive):
            os.remove(archive)
        with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
            for folder, _, names in os.walk(STAGE):
                for f in names:
                    full = os.path.join(folder, f)
                    z.write(full, os.path.join(NAME, os.path.relpath(full, STAGE)))
    else:
        for f in glob.glob(os.path.join(STAGE, "bin", "*")) + [os.path.join(STAGE, i) for i in installers]:
            os.chmod(f, 0o755)
        # tar keeps the executable bits that zip drops
        archive = os.path.join(DIST, NAME + ".tar.gz")
        with tarfile.open(archive, "w:gz") as t:
            t.add(STAGE, arcname=NAME)
    return archive


def prebuild_runtime_objects(s3):
    """Compiles the Stage 3 runtime objects into the staged tree (Stage 3 caches them in <stage3>/target)."""
    work = tempfile.mkdtemp(prefix="salivo-sdk-")
    src = os.path.join(work, "warm.sal")
    with open(src, "w") as fh:
        fh.write('module warm;\n\n><salivo.std.core::{outln};\n\nfunc main() -> int {\n    outln("ok");\n    return 0;\n}\n')
    env = dict(os.environ,
               SALIVO_SOURCE_FILE=src.replace("\\", "/"),
               SALIVO_BOOTSTRAP_OUTPUT=os.path.join(work, "warm" + EXE).replace("\\", "/"),
               SALIVO_STAGE3_DIR=os.path.join(s3, "compiler", "stage3").replace("\\", "/"),
               SALIVO_STD_DIR=os.path.join(ROOT, "std").replace("\\", "/"))
    if WINDOWS:
        env["PATH"] = env["PATH"] + os.pathsep + LLVM_BIN
    run([os.path.join(ROOT, "target", "bootstrap", "salivoc_gen2" + EXE)], env=env)
    shutil.rmtree(work, ignore_errors=True)
    shutil.rmtree(os.path.join(s3, "target", "ltocache"), ignore_errors=True)
    objs = sorted(os.path.basename(f) for f in glob.glob(os.path.join(s3, "target", "stage3_*.o")))
    if len(objs) != 8:
        sys.exit("expected 8 prebuilt runtime objects, got %s" % objs)


WASM_RUNTIMES = (("crates/salivo_backend/src/salivo_wasm_runtime.c", "stage3_wasm_runtime.o"),
                 ("compiler/stage3/runtime_shims.c", "stage3_wasm_shims.o"),
                 ("crates/salivo_backend/src/salivo_browser_runtime.c", "stage3_wasm_browser.o"))


def prebuild_wasm_runtime_objects(s3):
    """The wasm32 runtime objects Stage 3 links into WebAssembly modules (compileWasmModule) when the runtime
    sources are absent, with its flags."""
    clang = os.path.join(LLVM_BIN, "clang.exe") if WINDOWS else "clang"
    inc = os.path.join(s3, "crates", "salivo_backend", "src")
    for src, obj in WASM_RUNTIMES:
        run([clang, "--target=wasm32-unknown-unknown", "-nostdlib", "-ffreestanding", "-fno-builtin", "-mbulk-memory",
             "-Wno-override-module", "-Wno-incompatible-library-redeclaration", "-O2", "-I" + inc, "-c",
             os.path.join(s3, *src.split("/")), "-o", os.path.join(s3, "target", obj)])


RUST_RUNTIMES = ("salivo_task_runtime", "salivo_net_runtime", "salivo_sqlite_runtime", "salivo_aio_runtime", "sqlite3")


def prebuild_rust_runtime_objects(rt_dir):
    """Runtime objects for sf's Rust pipeline (packages and fallback builds), with the flags its linker uses,
    in <exe_dir>/../lib/salivo/rt/<arch>-<os>/ where an installed sf looks for them."""
    arch = {"amd64": "x86_64", "x86_64": "x86_64", "arm64": "aarch64", "aarch64": "aarch64"}[platform.machine().lower()]
    out = os.path.join(rt_dir, "%s-%s" % (arch, {"win32": "windows", "darwin": "macos"}.get(sys.platform, "linux")))
    os.makedirs(out, exist_ok=True)
    clang = os.path.join(LLVM_BIN, "clang.exe") if WINDOWS else "clang"
    for name in RUST_RUNTIMES:
        cmd = [clang, "-c", os.path.join(ROOT, "crates", "salivo_backend", "src", name + ".c"),
               "-o", os.path.join(out, name + ".o"), "-O3", "-ffunction-sections", "-fdata-sections", "-w"]
        if not WINDOWS:
            cmd.append("-fPIC")
        if "sqlite" in name:
            cmd.append("-DSQLITE_THREADSAFE=1")
        run(cmd)


def build_launcher(out):
    """"Salivo Setup.exe": a small launcher for install.ps1 carrying the Salivo icon (static CRT, no redistributable)."""
    work = tempfile.mkdtemp(prefix="salivo-launcher-")
    shutil.copy(os.path.join(ROOT, "sdk", "launcher", "setup.rc"), work)
    shutil.copy(os.path.join(ROOT, "assets", "salivo.ico"), work)
    run([os.path.join(LLVM_BIN, "llvm-rc.exe"), "/fo", os.path.join(work, "setup.res"), os.path.join(work, "setup.rc")], cwd=work)
    run([os.path.join(LLVM_BIN, "clang.exe"), "-O2", "-fms-runtime-lib=static", "-fuse-ld=lld-link",
         os.path.join(ROOT, "sdk", "launcher", "setup.c"), os.path.join(work, "setup.res"),
         "-o", out, "-luser32", "-Wl,/subsystem:console"])
    shutil.rmtree(work, ignore_errors=True)


def verify(archive):
    """Installs the archive into a scratch home (no PATH/registry/VS Code changes) and builds a program with it."""
    work = tempfile.mkdtemp(prefix="salivo-sdk-verify-")
    if WINDOWS:
        with zipfile.ZipFile(archive) as z:
            z.extractall(work)
    else:
        with tarfile.open(archive) as t:
            t.extractall(work)
    home = os.path.join(work, "home")
    os.makedirs(home)
    env = dict(os.environ)
    # The installed SDK must not lean on this machine's own Salivo install or source tree
    env["PATH"] = os.pathsep.join(p for p in env["PATH"].split(os.pathsep)
                                  if ".salivo" not in p.lower() and os.path.join("salivo", "target") not in p.lower())
    for k in [k for k in env if k.startswith("SALIVO_")]:
        del env[k]
    if WINDOWS:
        cmd = ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
               os.path.join(work, NAME, "install.ps1"), "-Quiet", "-NoSystemChanges", "-TargetHome", home]
    else:
        cmd = ["sh", os.path.join(work, NAME, "install.sh")]
        env["SALIVO_TARGET_HOME"] = home
        env["SALIVO_NO_SYSTEM_CHANGES"] = "1"
    r = subprocess.run(cmd, capture_output=True, text=True, env=env)
    print(r.stdout[-2500:], r.stderr[-1500:])
    ok = r.returncode == 0 and "compiled with the Stage 3 compiler" in r.stdout
    # The Rust pipeline (packages, fallback builds) must work from the installed SDK too
    prog = os.path.join(work, "rust_check.sal")
    with open(prog, "w") as fh:
        fh.write('module rustcheck;\n\n><salivo.std.core::{outln};\n\nfunc main() -> int {\n    outln("rust pipeline ok");\n    return 0;\n}\n')
    if WINDOWS:
        env["PATH"] = env["PATH"] + os.pathsep + LLVM_BIN
    rr = subprocess.run([os.path.join(home, ".salivo", "bin", "sf" + EXE), "run", "--compiler", "rust", "rust_check.sal"],
                        capture_output=True, text=True, env=env, cwd=work)
    print("rust pipeline:", (rr.stdout + rr.stderr).strip()[-300:])
    ok = ok and "rust pipeline ok" in rr.stdout
    # wasm32 links the prebuilt wasm runtime objects (the SDK has no runtime sources)
    wasm = os.path.join(work, "wasm_check.sal")
    with open(wasm, "w") as fh:
        fh.write('module wasmcheck;\n\n><salivo.std.core::{outln};\n\npub func main() -> int {\n    outln("wasm ok");\n    return 0;\n}\n')
    rw = subprocess.run([os.path.join(home, ".salivo", "bin", "sf" + EXE), "build", "wasm_check.sal", "--target", "wasm32"],
                        capture_output=True, text=True, env=env, cwd=work)
    built = any(f.endswith(".wasm") for _, _, fs in os.walk(work) for f in fs)
    print("wasm32 build:", "ok" if built else (rw.stdout + rw.stderr).strip()[-400:])
    ok = ok and built
    shutil.rmtree(work, ignore_errors=True)
    return ok


def build_windows_setup():
    """dist/salivo-<version>-windows-x64-setup.exe: an Inno Setup installer that runs the staged install.ps1."""
    candidates = [os.path.join(os.environ.get(v, ""), "Inno Setup 6", "ISCC.exe") for v in ("ProgramFiles(x86)", "ProgramFiles")]
    candidates.append(os.path.join(os.environ.get("LOCALAPPDATA", ""), "Programs", "Inno Setup 6", "ISCC.exe"))
    iscc = next((c for c in candidates if os.path.exists(c)), None)
    if not iscc:
        print("Inno Setup 6 not found: skipping the setup .exe")
        return None
    run([iscc, "/Q", "/DVersion=" + VERSION, "/DStage=" + STAGE, "/DOutDir=" + DIST, os.path.join(ROOT, "sdk", "windows", "salivo.iss")])
    return os.path.join(DIST, "salivo-%s-windows-x64-setup.exe" % VERSION)


DESCRIPTION = "Salivo programming language: compiler, standard library and tools"
LINUX_TOOLS = TOOLS + ("salivoc",)


def build_linux_packages():
    """dist/salivo_<version>_<amd64|arm64>.deb and dist/salivo-<version>-1.<x86_64|aarch64>.rpm: the SDK in /opt/salivo with
    /usr/bin links to its tools. Programs are linked with clang (wasm32 also needs lld)."""
    out = []
    deb_arch = "arm64" if ARCH == "arm64" else "amd64"
    if shutil.which("dpkg-deb"):
        root = tempfile.mkdtemp(prefix="salivo-deb-")
        shutil.copytree(STAGE, os.path.join(root, "opt", "salivo"), symlinks=True)
        os.makedirs(os.path.join(root, "usr", "bin"))
        for t in LINUX_TOOLS:
            os.symlink("/opt/salivo/bin/" + t, os.path.join(root, "usr", "bin", t))
        os.makedirs(os.path.join(root, "DEBIAN"))
        size = sum(os.path.getsize(os.path.join(d, f)) for d, _, fs in os.walk(os.path.join(root, "opt")) for f in fs) // 1024
        with open(os.path.join(root, "DEBIAN", "control"), "w") as fh:
            fh.write("Package: salivo\nVersion: %s\nArchitecture: %s\nMaintainer: Serion89 <205588838+Serion89@users.noreply.github.com>\n"
                     "Installed-Size: %d\nDepends: clang\nRecommends: lld\nSection: devel\nPriority: optional\n"
                     "Homepage: https://github.com/Serion89/Salivo\nDescription: %s\n"
                     " sf (build, run, check, fmt, lint, test), the self-hosted Stage 3 compiler, spm, salivo-lsp\n"
                     " and the standard library. The VS Code extension is in /opt/salivo/vscode.\n" % (VERSION, deb_arch, size, DESCRIPTION))
        with open(os.path.join(root, "DEBIAN", "postinst"), "w") as fh:
            fh.write("#!/bin/sh\nset -e\necho 'Salivo %s installed. Try: sf run hello.sal'\n"
                     "echo 'VS Code extension: code --install-extension /opt/salivo/vscode/salivo-%s.vsix'\n" % (VERSION, VERSION))
        os.chmod(os.path.join(root, "DEBIAN", "postinst"), 0o755)
        deb = os.path.join(DIST, "salivo_%s_%s.deb" % (VERSION, deb_arch))
        run(["dpkg-deb", "--root-owner-group", "--build", root, deb])
        shutil.rmtree(root, ignore_errors=True)
        out.append(deb)
    if shutil.which("rpmbuild"):
        top = tempfile.mkdtemp(prefix="salivo-rpm-")
        spec = os.path.join(top, "salivo.spec")
        links = "\n".join("ln -s /opt/salivo/bin/%s %%{buildroot}/usr/bin/%s" % (t, t) for t in LINUX_TOOLS)
        with open(spec, "w") as fh:
            fh.write("Name: salivo\nVersion: %s\nRelease: 1\nSummary: %s\nLicense: FSL-1.1-ALv2\n"
                     "URL: https://github.com/Serion89/Salivo\nRequires: clang\nRecommends: lld\n"
                     "AutoReqProv: no\n%%global debug_package %%{nil}\n%%global __os_install_post %%{nil}\n\n"
                     "%%description\n%s. The VS Code extension is in /opt/salivo/vscode.\n\n"
                     "%%install\nmkdir -p %%{buildroot}/opt %%{buildroot}/usr/bin\ncp -a %s %%{buildroot}/opt/salivo\n%s\n\n"
                     "%%files\n/opt/salivo\n%s\n" % (VERSION, DESCRIPTION, DESCRIPTION, STAGE, links,
                                                    "\n".join("/usr/bin/" + t for t in LINUX_TOOLS)))
        run(["rpmbuild", "-bb", "--define", "_topdir " + top, spec])
        for f in glob.glob(os.path.join(top, "RPMS", "*", "*.rpm")):
            dst = os.path.join(DIST, os.path.basename(f))
            shutil.copy2(f, dst)
            out.append(dst)
        shutil.rmtree(top, ignore_errors=True)
    if not out:
        print("dpkg-deb / rpmbuild not found: skipping the Linux packages")
    return out


if __name__ == "__main__":
    z = build()
    print("built", z, "%.1f MB" % (os.path.getsize(z) / 2**20))
    for pkg in [build_windows_setup()] if WINDOWS else (build_linux_packages() if sys.platform.startswith("linux") else []):
        if pkg:
            print("built", pkg, "%.1f MB" % (os.path.getsize(pkg) / 2**20))
    if "--verify" in sys.argv:
        good = verify(z)
        print("VERIFY", "PASSED" if good else "FAILED")
        sys.exit(0 if good else 1)
