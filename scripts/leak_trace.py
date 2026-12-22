#!/usr/bin/env python3
# SPDX-License-Identifier: FSL-1.1-ALv2
"""Shows where the allocations that leak_audit.py counts come from: runs a program's main twice and prints the call
stack (function and source line) of every allocation the second call leaves behind, most frequent first. Windows, LLVM.

    python scripts/leak_trace.py --salivoc PATH [--top N] [--depth N] file.sal...
"""
import argparse
import concurrent.futures as cf
import glob
import os
import subprocess
import tempfile

from leak_audit import ROOT, rewrite

HOOK = r"""
#include <windows.h>
#include <dbghelp.h>
#include <stdio.h>
#include <stdlib.h>
#define DEPTH 24
typedef struct { long long p; void *st[DEPTH]; int n; } Rec;
static Rec *recs; static long cap, cnt; static int on; static SRWLOCK lk = SRWLOCK_INIT;
void leak_note(long long p) {
    if (!on) return;
    AcquireSRWLockExclusive(&lk);
    if (cnt == cap) { cap = cap ? cap * 2 : 4096; recs = realloc(recs, cap * sizeof(Rec)); }
    Rec *r = &recs[cnt++]; r->p = p; r->n = CaptureStackBackTrace(1, DEPTH, r->st, NULL);
    ReleaseSRWLockExclusive(&lk);
}
static int live(long long p) {
    MEMORY_BASIC_INFORMATION m;
    if (!VirtualQuery((void *)(p - 48), &m, sizeof m) || m.State != MEM_COMMIT) return 0;
    if ((*(unsigned long long *)(p - 8) >> 32) == (6491925569930788864ULL >> 32)) return 1;
    return *(long long *)(p - 16) == 6000010996841663813LL;
}
static int cmpp(const void *a, const void *b) {
    const Rec *x = *(Rec **)a, *y = *(Rec **)b;
    if (x->p != y->p) return x->p < y->p ? -1 : 1;
    return x < y ? -1 : 1;
}
static int cmps(const void *a, const void *b) { return memcmp((*(Rec **)a)->st, (*(Rec **)b)->st, sizeof ((Rec *)0)->st); }
void leak_begin(void) { on = 1; }
void leak_end(void) {
    int top = atoi(getenv("LEAK_TOP")), depth = atoi(getenv("LEAK_DEPTH"));
    on = 0;
    Rec **v = malloc((cnt + 1) * sizeof *v); long i, n = 0, k = 0;
    for (i = 0; i < cnt; i++) v[i] = &recs[i];
    qsort(v, cnt, sizeof *v, cmpp);
    for (i = 0; i < cnt; i++) if ((i + 1 == cnt || v[i + 1]->p != v[i]->p) && live(v[i]->p)) v[n++] = v[i];
    qsort(v, n, sizeof *v, cmps);
    struct G { Rec *r; long c; } *g = malloc((n + 1) * sizeof *g);
    for (i = 0; i < n; i++) if (k && !cmps(&g[k - 1].r, &v[i])) g[k - 1].c++; else { g[k].r = v[i]; g[k++].c = 1; }
    for (i = 1; i < k; i++) { struct G t = g[i]; long j = i; while (j && g[j - 1].c < t.c) { g[j] = g[j - 1]; j--; } g[j] = t; }
    HANDLE h = GetCurrentProcess();
    SymSetOptions(SYMOPT_LOAD_LINES | SYMOPT_UNDNAME); SymInitialize(h, NULL, TRUE);
    printf("@@trace %ld live, %ld stacks\n", n, k);
    for (i = 0; i < k && i < top; i++) {
        printf("%6ld ", g[i].c);
        int shown = 0;
        for (int d = 0; d < g[i].r->n && shown < depth; d++) {
            char b[sizeof(SYMBOL_INFO) + 256]; SYMBOL_INFO *s = (SYMBOL_INFO *)b; DWORD64 o; DWORD c;
            IMAGEHLP_LINE64 l; l.SizeOfStruct = sizeof l;
            memset(b, 0, sizeof b); s->SizeOfStruct = sizeof *s; s->MaxNameLen = 255;
            DWORD64 a = (DWORD64)g[i].r->st[d] - 1;
            if (!SymFromAddr(h, a, &o, s)) strcpy(s->Name, "?");
            if (!strcmp(s->Name, "salivo_alloc") || !strcmp(s->Name, "salivo_str_alloc") || !strcmp(s->Name, "salivo_alloc_hdr") || !strcmp(s->Name, "salivo_alloc_big")) continue;
            int ln = SymGetLineFromAddr64(h, a, &c, &l) ? (int)l.LineNumber : 0;
            printf("%s%s:%d", shown++ ? " < " : "", s->Name, ln);
            if (!strcmp(s->Name, "leakAuditMain")) break;
        }
        printf("\n");
    }
    fflush(stdout);
}
"""


def trace(path, a, hook, work):
    name = os.path.basename(path)[:-4]
    d = os.path.join(work, name)
    os.makedirs(d, exist_ok=True)
    fwd = lambda p: p.replace("\\", "/")
    with open(path, encoding="utf-8") as fh:
        src = rewrite(fh.read())
    if src is None:
        return "no single plain main"
    sal, exe, ll = os.path.join(d, "t.sal"), os.path.join(d, "t.exe"), os.path.join(d, "t.exe.ll")
    with open(sal, "w", encoding="utf-8", newline="\n") as fh:
        fh.write(src)
    env = dict(os.environ, SALIVO_BACKEND="llvm", SALIVO_SOURCE_FILE=fwd(sal), SALIVO_BOOTSTRAP_OUTPUT=fwd(exe), SALIVO_OPT="0",
               SALIVO_DEBUG="1", SALIVO_STAGE3_DIR=fwd(ROOT) + "/compiler/stage3", SALIVO_STD_DIR=fwd(ROOT) + "/std",
               LEAK_TOP=str(a.top), LEAK_DEPTH=str(a.depth))
    c = subprocess.run([a.salivoc], env=env, capture_output=True, stdin=subprocess.DEVNULL)
    if not os.path.exists(exe):
        return "does not compile: " + (c.stdout + c.stderr).decode("utf-8", "replace")[-300:]
    with open(ll, encoding="utf-8") as fh:
        ir = fh.read()
    small = "  store atomic i64 %an, ptr %acp monotonic, align 8\n  ret ptr %p\n"
    big = "  store atomic i64 %nxt, ptr @salivo_ac_local monotonic, align 8\n  ret ptr %usr\n"
    assert ir.count(small) == 1 and ir.count(big) == 1
    ir = ir.replace(small, small.replace("  ret", "  %lk = ptrtoint ptr %p to i64\n  call void @leak_note(i64 %lk)\n  ret"))
    ir = ir.replace(big, big.replace("  ret", "  call void @leak_note(i64 %usr_hi)\n  ret"))
    # the wrapper's own reads of the counter bracket the audited call
    at = ir.index("define i64 @main(") if "define i64 @main(" in ir else max(ir.find("@main("), ir.find("@salivo_user_main("))
    body, rest = ir[at:].split("\n}\n", 1)
    call = "call i64 @activeAllocations()" if "call i64 @activeAllocations()" in body else "call i64 @activeallocations()"
    parts = body.split(call)
    if len(parts) == 4:
        # the audit also reads the counter before the first call (what the first call leaves behind): not part of the bracket
        parts = [parts[0] + call + parts[1], parts[2], parts[3]]
    if len(parts) != 3:
        return "wrapper not found: " + body[:400]
    parts[1] = "\n  call void @leak_begin()" + parts[1] if not parts[1].startswith(",") else parts[1].replace("\n", "\n  call void @leak_begin()\n", 1)
    parts[2] = parts[2].replace("\n", "\n  call void @leak_end()\n", 1)
    ir = ir[:at] + call.join(parts) + "\n}\n" + rest
    ir += "\ndeclare void @leak_note(i64)\ndeclare void @leak_begin()\ndeclare void @leak_end()\n"
    with open(ll, "w", encoding="utf-8", newline="\n") as fh:
        fh.write(ir)
    objs = glob.glob(os.path.join(ROOT, "target", "stage3_*.o"))
    l = subprocess.run(["clang", "-Wno-override-module", "-O0", "-g", "-fuse-ld=lld-link", "-Wl,/debug", ll, hook, "-o", exe, "-lmsvcrt", "-lucrt",
                        "-llegacy_stdio_definitions", "-Xlinker", "/NODEFAULTLIB:libcmt"] + objs +
                       ["-lws2_32", "-luser32", "-ladvapi32", "-lbcrypt", "-lpdh", "-liphlpapi", "-lshell32", "-lgdi32", "-lversion", "-ldbghelp"],
                       capture_output=True)
    if l.returncode:
        return "link: " + l.stderr.decode("utf-8", "replace")[-600:]
    try:
        r = subprocess.run([exe], cwd=d, env=env, capture_output=True, timeout=100, stdin=subprocess.DEVNULL)
    except subprocess.TimeoutExpired:
        return "timeout"
    out = r.stdout.decode("utf-8", "replace")
    return out[out.index("@@trace"):].split("\r\n\r\n@@leak")[0] if "@@trace" in out else "no trace (exit %d)" % r.returncode


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--salivoc", required=True)
    p.add_argument("--top", type=int, default=15)
    p.add_argument("--depth", type=int, default=6)
    p.add_argument("--jobs", type=int, default=4)
    p.add_argument("files", nargs="+")
    a = p.parse_args()
    a.salivoc = os.path.abspath(a.salivoc)
    work = tempfile.mkdtemp(prefix="leak_trace_")
    c, hook = os.path.join(work, "hook.c"), os.path.join(work, "hook.o")
    with open(c, "w") as fh:
        fh.write(HOOK)
    subprocess.run(["clang", "-O1", "-w", "-c", c, "-o", hook], check=True)
    with cf.ThreadPoolExecutor(a.jobs) as ex:
        for f, out in zip(a.files, ex.map(lambda f: trace(os.path.abspath(f), a, hook, work), a.files)):
            print("== " + f + "\n" + out)


if __name__ == "__main__":
    main()
