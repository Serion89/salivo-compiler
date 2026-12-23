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

POSITIVE = ["lea_args", "absent_payload", "global_store", "modules", "decl_order", "void_ok", "global_types", "nested_set", "type_names", "builtin_names", "member_types", "string_free", "u3_misc", "rtstr_diff", "rtstr_dead", "alloc_diff", "cfile_diff", "task_diff", "thread_diff", "aio_diff", "http_diff", "fnvalue_scope", "str_leak", "db_diff", "db_leak", "db_stress", "wrap", "atomic", "tls", "os_layer", "net", "mem", "fmt", "fs", "fs_durable", "fs_unicode", "fs_long", "env", "process", "sysinfo", "ident", "time", "sync", "compress", "crypto", "rsa", "shims", "immut_ok", "edge_a", "edge_b", "edge_c", "text_scale", "fs_copymode", "fs_dirread", "fs_kind", "fs_clean", "io_stdout"] + (["extern_win", "callback", "gfx", "gfx_diff", "gfx_f32"] if windows else ["extern_posix"])
# name: (SALIVO_OVERFLOW_CHECKS on, text the output must contain)
TRAPS = {
    "wrap_checked": (True, ""),
    "vecoob_remove": (False, "Vec::remove"),
    "vecoob_insert": (False, "Vec::insert"),
    "vecoob_swapremove": (False, "Vec::swapRemove"),
}

NEGATIVE = {
    "neg_call_variable": "'f' is not callable: it is a variable",
    "neg_void_let": "'nothing' returns nothing: its result cannot be used as a value",
    "neg_void_arg": "'nothing' returns nothing: its result cannot be used as a value",
    "neg_void_if": "'nothing' returns nothing: its result cannot be used as a value",
    "neg_assert_text": "argument 1 of 'assertEq' expects int, found string: use assertStrEq",
    "neg_assertne_text": "argument 2 of 'assertNe' expects int, found string: use assertStrNe",
    "neg_type_names": "expected 'int', found 'Vec'",
    "neg_type_names2": "'Span' has no member 'zz'",
    "neg_index": "elements are not read with [ ]: use get<T>(v, i)",
    "neg_extern_user": "only allowed in runtime and std modules",
    "neg_threadlocal_user": "only allowed in runtime and std modules",
    "neg_import_runtime": "runtime modules cannot be imported",
    "neg_immutable_let": "'x' is reassigned here but declared immutable: declare it 'let mut x'",
    "neg_field_write": "a field of 'p' is assigned here but 'p' is declared immutable",
    "neg_missing_field": "struct literal 'Pair' is missing field 'b'",
    "neg_dup_variant": "duplicate variant 'Red' in enum 'Color'",
    "neg_recursive_instantiation": "recursive instantiation never terminates",
}


def compile_one(name, backend, hook, overflow=True, target=None):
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
    if target:
        env["SALIVO_TARGET_OS"], env["SALIVO_TARGET_TRIPLE"] = target
        env["SALIVO_SYSROOT"] = OUT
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

# macOS code generation on any host: the small program must get as far as the missing library of the Mac. macOS keeps the C
# runtime, so a function that only the Salivo runtime modules define is undefined in this target alone.
if not names or "mac_codegen" in names:
    exe, rc, log = compile_one("void_ok", "kiln", True, target=("macos", "arm64-apple-macosx13.0.0"))
    check("mac_codegen", rc == 0 or "no libSystem.B.tbd found" in log, log)

print("FAILED: %d" % fails if fails else "ALL PASSED")
sys.exit(1 if fails else 0)
