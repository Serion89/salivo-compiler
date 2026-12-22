"""The runtime-module features, compiled straight with a Stage 3 compiler (sf's own front end would
reject `extern` / `threadlocal` in a user file). SALIVO_RUNTIME_TEST=1 lets a user file use them.

    python tests/runtime_feat/run.py [--comp=PATH] [--backend=llvm|kiln|both] [name ...]

Every positive test prints "OK <name>"; the TRAPS programs must exit non-zero (wrap_checked: an ordinary function still traps; vecoob_*: Vec index panics); the neg_*
files must be rejected with a front-end error (no SALIVO_RUNTIME_TEST).
"""
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
comp = os.environ.get("SALIVO_STAGE3_COMPILER") or os.path.join(ROOT, "build", "stage3.exe")
backends = ["llvm", "kiln"]
names = []
for a in sys.argv[1:]:
    if a.startswith("--comp="):
        comp = a[7:]
    elif a.startswith("--backend="):
        backends = ["llvm", "kiln"] if a[10:] == "both" else [a[10:]]
    else:
        names.append(a)
OUT = os.path.join(ROOT, "build", "runtime_feat")
os.makedirs(OUT, exist_ok=True)
windows = os.name == "nt"

POSITIVE = ["u3_misc", "rtstr_diff", "rtstr_dead", "alloc_diff", "cfile_diff", "task_diff", "thread_diff", "aio_diff", "http_diff", "fnvalue_scope", "str_leak", "db_diff", "db_leak", "db_stress", "wrap", "atomic", "tls", "os_layer", "net", "mem", "fmt", "fs", "env", "process", "sysinfo", "time", "sync", "compress", "crypto", "rsa", "shims", "immut_ok", "edge_a", "edge_b", "edge_c"] + (["extern_win", "callback", "gfx", "gfx_diff", "gfx_f32"] if windows else ["extern_posix"])
# name: (SALIVO_OVERFLOW_CHECKS on, text the output must contain)
TRAPS = {
    "wrap_checked": (True, ""),
    "vecoob_remove": (False, "Vec::remove"),
    "vecoob_insert": (False, "Vec::insert"),
    "vecoob_swapremove": (False, "Vec::swapRemove"),
}

NEGATIVE = {
    "neg_extern_user": "only allowed in runtime and std modules",
    "neg_threadlocal_user": "only allowed in runtime and std modules",
    "neg_import_runtime": "runtime modules cannot be imported",
    "neg_immutable_let": "'x' is reassigned here but declared immutable: declare it 'let mut x'",
    "neg_field_write": "a field of 'p' is assigned here but 'p' is declared immutable",
    "neg_missing_field": "struct literal 'Pair' is missing field 'b'",
    "neg_dup_variant": "duplicate variant 'Red' in enum 'Color'",
    "neg_recursive_instantiation": "recursive instantiation never terminates",
}


def compile_one(name, backend, hook, overflow=True):
    env = dict(os.environ)
    env["PATH"] = env["PATH"] + r";C:\Program Files\LLVM\bin"
    env["SALIVO_SOURCE_FILE"] = os.path.join(HERE, name + ".sal")
    exe = os.path.join(OUT, "%s_%s.exe" % (name, backend))
    env["SALIVO_BOOTSTRAP_OUTPUT"] = exe
    env["SALIVO_STAGE3_DIR"] = os.path.join(ROOT, "compiler", "stage3")
    env["SALIVO_STD_DIR"] = os.path.join(ROOT, "std")
    env["SALIVO_TARGET_OS"] = "windows" if windows else "linux"
    env["SALIVO_TARGET_TRIPLE"] = "x86_64-pc-windows-msvc" if windows else "x86_64-unknown-linux-gnu"
    env.pop("SALIVO_RUNTIME_TEST", None)
    env.pop("SALIVO_OVERFLOW_CHECKS", None)
    if hook:
        env["SALIVO_RUNTIME_TEST"] = "1"
    if overflow:
        env["SALIVO_OVERFLOW_CHECKS"] = "1"
    if backend == "kiln":
        env["SALIVO_BACKEND"] = "kiln"
    else:
        env.pop("SALIVO_BACKEND", None)
    if os.path.exists(exe):
        os.remove(exe)
    r = subprocess.run([comp], cwd=ROOT, env=env, capture_output=True, text=True)
    return exe, r.returncode, r.stdout + r.stderr


fails = 0


def check(label, ok, detail=""):
    global fails
    print(("PASS " if ok else "FAIL ") + label)
    if not ok:
        fails += 1
        print("    " + detail.strip().replace("\n", "\n    ")[-1500:])


for backend in backends:
    for name in POSITIVE:
        if names and name not in names:
            continue
        exe, rc, log = compile_one(name, backend, True)
        if rc != 0 or not os.path.exists(exe):
            check("%s [%s] compile" % (name, backend), False, log)
            continue
        r = subprocess.run([exe], capture_output=True, text=True, timeout=120)
        check("%s [%s]" % (name, backend), r.returncode == 0 and ("OK " + name.split("_")[0]) in r.stdout, r.stdout + r.stderr)
    # Programs that must stop with a non-zero exit before printing "after" (and print the expected text, if any)
    for tname, (overflow, want) in TRAPS.items():
        if names and tname not in names:
            continue
        exe, rc, log = compile_one(tname, backend, overflow)
        if rc != 0 or not os.path.exists(exe):
            check("%s [%s] compile" % (tname, backend), False, log)
            continue
        r = subprocess.run([exe], capture_output=True, text=True, timeout=60)
        check("%s [%s] traps" % (tname, backend), r.returncode != 0 and "after" not in r.stdout and want in r.stdout + r.stderr, r.stdout + r.stderr)

for name, text in NEGATIVE.items():
    if names and name not in names:
        continue
    exe, rc, log = compile_one(name, "llvm", False)
    check("%s rejected" % name, rc != 0 and text in log, log)

print("FAILED: %d" % fails if fails else "ALL PASSED")
sys.exit(1 if fails else 0)
