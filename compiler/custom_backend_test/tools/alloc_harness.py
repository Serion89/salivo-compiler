# SPDX-License-Identifier: FSL-1.1-Apache-2.0
"""D8.1 allocator harness: raw salivo_alloc / salivo_reallocate / salivo_deallocate at sizes 1 to 100 MB and
alignments 8 to 4096, a block freed on another thread, page-region reuse and the live-allocation count.

salivo.std.mem's alloc functions use the C runtime's allocator, so Salivo source cannot reach the over-aligned
paths of the IR allocator; this appends alloc_harness.ll to a trivial program's .ll and runs it with clang (-O0)
and with Kiln (`ll-obj` and Kiln's PE linker).

    python compiler/custom_backend_test/tools/alloc_harness.py          (KILN_SALIVOC selects the Stage 3 compiler)
"""
import os
import re
import sys

sys.argv = [sys.argv[0], "--no-build", "--native", "--link=kiln"]
import ll_diff  # noqa: E402  (shares the runtime objects and both links)

HERE = os.path.dirname(os.path.abspath(__file__))
work = os.path.join(ll_diff.ROOT, "target", "alloc_harness")
os.makedirs(work, exist_ok=True)
src = os.path.join(work, "trivial.sal")
open(src, "w").write('module main;\n><salivo.std.core::{outln};\nfunc main() -> int {\n    outln("hi");\n    return 0;\n}\n')
exe = os.path.join(work, "trivial.exe")
env = dict(os.environ, SALIVO_SOURCE_FILE=src, SALIVO_BOOTSTRAP_OUTPUT=exe,
           SALIVO_STAGE3_DIR=os.path.join(ll_diff.ROOT, "compiler", "stage3"), SALIVO_STD_DIR=os.path.join(ll_diff.ROOT, "std"))
code, out, err = ll_diff.run([ll_diff.SALIVOC], env=env, timeout=300)
if code != 0 or not os.path.exists(exe + ".ll"):
    sys.exit("Stage 3 did not build the trivial program:\n" + out + err)

NUL = "\\00"
NL = "\\0A"


def cstr(name, text):
    return '@%s = private constant [%d x i8] c"%s%s"' % (name, len(text) + 1, text.replace("\n", NL), NUL)


h = open(os.path.join(HERE, "alloc_harness.ll"), encoding="utf-8").read()
h = re.sub(r"^@h_failfmt .*$", lambda m: cstr("h_failfmt", "FAIL code=%lld size=%lld align=%lld\n"), h, flags=re.M)
h = re.sub(r"^@h_okfmt .*$", lambda m: cstr("h_okfmt", "harness OK %lld\n"), h, flags=re.M)
ir = open(exe + ".ll", encoding="utf-8").read()
marker = "  call void @salivo_set_str_alloc(ptr @salivo_str_alloc)\n"
assert ir.count(marker) == 1, "main's prologue changed"
ll = os.path.join(work, "h.ll")
open(ll, "w", encoding="utf-8").write(ir.replace(marker, marker + "  call void @h_run()\n") + "\n" + h)

failed = False
ll_diff.KILN_LINK = False
llvm_exe = os.path.join(work, "h_llvm.exe")
code, out, err = ll_diff.link(ll, llvm_exe)
if code != 0:
    sys.exit("clang link failed:\n" + (out + err)[-600:])
code, out, err = ll_diff.run([llvm_exe], cwd=work, timeout=300)
print("llvm -O0: rc %d %r" % (code, out))
failed |= code != 0 or "harness OK 0" not in out

obj = os.path.join(work, "h.obj")
code, out, err = ll_diff.run([ll_diff.EXE, "ll-obj", ll, obj], timeout=600)
if code != 0:
    sys.exit("Kiln ll-obj failed:\n" + (out + err)[-600:])
kexe = os.path.join(work, "h_kiln.exe")
code, out, err = ll_diff.kiln_link(obj, kexe)
if code != 0:
    sys.exit("Kiln link failed:\n" + (out + err)[-600:])
code, out, err = ll_diff.run([kexe], cwd=work, timeout=300)
print("kiln:     rc %d %r" % (code, out))
failed |= code != 0 or "harness OK 0" not in out
sys.exit(1 if failed else 0)
