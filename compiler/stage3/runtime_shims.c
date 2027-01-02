/* SPDX-License-Identifier: FSL-1.1-ALv2 */
/* std `rt*` intrinsics that the host backend lowers inline; Stage 3 links these instead. */
#if defined(__linux__) && !defined(_GNU_SOURCE)
#define _GNU_SOURCE /* REG_RSP in <ucontext.h> (salivo_fatal_init) */
#endif
#ifdef __wasm__
#include "salivo_wasm_libc.h"
#else
#include <stdlib.h>
#include <string.h>
#endif

/* Salivo passes strings as 64-bit address slots: take them as long long so the signatures match the
   IR on 32-bit targets too (wasm32 would otherwise link the call to a trap) */
long long rtcharat(long long s, long long i) {
    return s ? (long long)((const unsigned char*)(size_t)s)[i] : 0;
}

void rtexit(long long code) {
    exit((int)code);
}

long long rtfloattoint(double f) {
    return (long long)f;
}

long long rtstrtoptr(long long s) {
    return s;
}

/* Slot and `global let` accessors (rtmemreadval, rtglobalget, ...) are defined in the IR preamble. */

/* ---- HashMap<K, V> lookup index ----
   Map object: { len, cap, entries, index, index_cap }; entries = cap x { key, value }.
   Lookups build an open-addressing index (slot = entry + 1, load <= 1/2) once a map holds 8+ keys.
   The low bit of index_cap records the key kind (0 = string contents, 1 = 64-bit identity), so a map
   probed both ways just rebuilds. salivo_map_index_add extends the index after an insert;
   salivo_map_index_remove fixes it for a removal (backward-shift delete, no rebuild).
   Slots are verified against the entry key. */
typedef struct { long long len, cap, entries, index, index_cap; } SalivoMapObj;

static unsigned long long shim_str_hash(const char* s) {
    unsigned long long h = 1469598103934665603ULL;
    while (*s) { h ^= (unsigned char)*s++; h *= 1099511628211ULL; }
    return h;
}

static unsigned long long shim_int_hash(unsigned long long x) {
    x ^= x >> 33; x *= 0xff51afd7ed558ccdULL; x ^= x >> 33; x *= 0xc4ceb9fe1a85ec53ULL; x ^= x >> 33;
    return x;
}

static long long shim_map_raw_key(SalivoMapObj* m, long long i) { return ((long long*)m->entries)[2 * i]; }

static const char* shim_map_key(SalivoMapObj* m, long long i) {
    const char* k = (const char*)shim_map_raw_key(m, i);
    return k ? k : "";
}

static unsigned long long shim_entry_hash(SalivoMapObj* m, long long i, int kind) {
    return kind ? shim_int_hash((unsigned long long)shim_map_raw_key(m, i)) : shim_str_hash(shim_map_key(m, i));
}

static void shim_index_insert(SalivoMapObj* m, long long i) {
    long long* ix = (long long*)m->index;
    int kind = (int)(m->index_cap & 1);
    unsigned long long mask = (unsigned long long)(m->index_cap & ~1LL) - 1;
    unsigned long long h = shim_entry_hash(m, i, kind) & mask;
    while (ix[h]) h = (h + 1) & mask;
    ix[h] = i + 1;
}

void salivo_map_index_free(SalivoMapObj* m) {
    if (m && m->index) {
        free((void*)m->index);
        m->index = 0;
        m->index_cap = 0;
    }
}

/* std/runtime/shims.sal calls salivo_map_index_free through this integer-address entry (the IR declares
   the exported one with a `ptr` parameter, which cannot share a name with a Salivo extern). */
void salivo_c_map_index_free(long long m) { salivo_map_index_free((SalivoMapObj*)m); }

/* the lookup index below is std/runtime/shims.sal on Windows and Linux (salivo_map_index_free stays here: the IR
   drop code calls it with a pointer, and wasm32 builds this file as is). */
#if !defined(SALIVO_RT_MODULES) || (!defined(_WIN32) && !defined(__linux__))
/* Slot of the index that holds entry i, or -1 */
static long long shim_slot_of(SalivoMapObj* m, long long i) {
    long long* ix = (long long*)m->index;
    int kind = (int)(m->index_cap & 1);
    unsigned long long mask = (unsigned long long)(m->index_cap & ~1LL) - 1;
    for (unsigned long long h = shim_entry_hash(m, i, kind) & mask; ix[h]; h = (h + 1) & mask) {
        if (ix[h] == i + 1) return (long long)h;
    }
    return -1;
}

/* Called by salivo_map_remove_at before it moves the last entry into slot idx: drops idx from the index and renames
   the last entry's slot, so a removal costs O(1) instead of a rebuild of the whole index on the next lookup. */
void salivo_map_index_remove(long long handle, long long idx) {
    SalivoMapObj* m = (SalivoMapObj*)handle;
    if (!m || !m->index) return;
    long long* ix = (long long*)m->index;
    int kind = (int)(m->index_cap & 1);
    unsigned long long mask = (unsigned long long)(m->index_cap & ~1LL) - 1;
    long long last = m->len - 1;
    long long s = shim_slot_of(m, idx);
    if (s < 0) { salivo_map_index_free(m); return; }
    unsigned long long i = (unsigned long long)s, j = i;
    for (;;) {
        j = (j + 1) & mask;
        long long e = ix[j];
        if (!e) break;
        unsigned long long k = shim_entry_hash(m, e - 1, kind) & mask;
        int stay = i <= j ? (i < k && k <= j) : (i < k || k <= j);
        if (!stay) { ix[i] = e; i = j; }
    }
    ix[i] = 0;
    if (idx != last) {
        long long s2 = shim_slot_of(m, last);
        if (s2 < 0) { salivo_map_index_free(m); return; }
        ix[s2] = idx + 1;
    }
}

void salivo_map_index_add(long long handle, long long i) {
    SalivoMapObj* m = (SalivoMapObj*)handle;
    if (!m || !m->index) return;
    if (m->len * 2 > (m->index_cap & ~1LL)) { salivo_map_index_free(m); return; }
    shim_index_insert(m, i);
}

/* Returns 1 when m has an index of the given kind (building it if needed), 0 to fall back to a scan. */
static int shim_index_ready(SalivoMapObj* m, int kind) {
    if (m->index && (int)(m->index_cap & 1) == kind) return 1;
    salivo_map_index_free(m);
    long long cap = 16;
    while (cap < m->len * 2 + 2) cap <<= 1;
    m->index = (long long)calloc((size_t)cap, sizeof(long long));
    if (!m->index) return 0;
    m->index_cap = cap | kind;
    for (long long i = 0; i < m->len; i++) shim_index_insert(m, i);
    return 1;
}

long long salivo_map_find_str(long long handle, long long key) {
    SalivoMapObj* m = (SalivoMapObj*)handle;
    if (!m) return -1;
    const char* k = key ? (const char*)key : "";
    if (m->len < 8 || !shim_index_ready(m, 0)) {
        for (long long i = 0; i < m->len; i++) if (strcmp(shim_map_key(m, i), k) == 0) return i;
        return -1;
    }
    long long* ix = (long long*)m->index;
    unsigned long long mask = (unsigned long long)(m->index_cap & ~1LL) - 1;
    for (unsigned long long h = shim_str_hash(k) & mask; ix[h]; h = (h + 1) & mask) {
        long long i = ix[h] - 1;
        if (i < m->len && strcmp(shim_map_key(m, i), k) == 0) return i;
    }
    return -1;
}

long long salivo_map_find_int(long long handle, long long key) {
    SalivoMapObj* m = (SalivoMapObj*)handle;
    if (!m) return -1;
    if (m->len < 8 || !shim_index_ready(m, 1)) {
        for (long long i = 0; i < m->len; i++) if (shim_map_raw_key(m, i) == key) return i;
        return -1;
    }
    long long* ix = (long long*)m->index;
    unsigned long long mask = (unsigned long long)(m->index_cap & ~1LL) - 1;
    for (unsigned long long h = shim_int_hash((unsigned long long)key) & mask; ix[h]; h = (h + 1) & mask) {
        long long i = ix[h] - 1;
        if (i < m->len && shim_map_raw_key(m, i) == key) return i;
    }
    return -1;
}

#endif

/* ---- Scratch string cache: memo tables for the compiler, emptied explicitly by the caller ---- */
typedef struct { char* key; char* value; } ShimKV;
static ShimKV* shim_kv;
static long long shim_kv_cap, shim_kv_len;

long long salivo_scratch_clear(void) {
    for (long long i = 0; i < shim_kv_cap; i++) {
        free(shim_kv[i].key);
        free(shim_kv[i].value);
    }
    free(shim_kv);
    shim_kv = NULL;
    shim_kv_cap = shim_kv_len = 0;
    return 0;
}

static ShimKV* shim_kv_slot(ShimKV* table, long long cap, const char* key) {
    unsigned long long mask = (unsigned long long)cap - 1;
    unsigned long long h = shim_str_hash(key) & mask;
    while (table[h].key && strcmp(table[h].key, key) != 0) h = (h + 1) & mask;
    return &table[h];
}

long long salivo_scratch_get(const char* key) {
    if (!shim_kv || !key) return 0;
    ShimKV* s = shim_kv_slot(shim_kv, shim_kv_cap, key);
    return s->key ? (long long)s->value : 0;
}

long long salivo_scratch_put(const char* key, const char* value) {
    if (!key || !value) return 0;
    if ((shim_kv_len + 1) * 2 > shim_kv_cap) {
        long long cap = shim_kv_cap ? shim_kv_cap * 2 : 256;
        ShimKV* table = (ShimKV*)calloc((size_t)cap, sizeof(ShimKV));
        if (!table) return 0;
        for (long long i = 0; i < shim_kv_cap; i++) {
            if (shim_kv[i].key) *shim_kv_slot(table, cap, shim_kv[i].key) = shim_kv[i];
        }
        free(shim_kv);
        shim_kv = table;
        shim_kv_cap = cap;
    }
    ShimKV* s = shim_kv_slot(shim_kv, shim_kv_cap, key);
    if (s->key) {
        free(s->value);
    } else {
        s->key = strdup(key);
        shim_kv_len++;
    }
    s->value = strdup(value);
    return 0;
}

/* ---- activeAllocations: every thread's thread-local counter, summed on read ----
   Threads register their counter's address when they start (main, and the runtime's thread procs via
   salivo_thread_hooks) and unregister when they end, folding the final count into ac_retired. */
typedef struct ShimAcNode { long long* count; struct ShimAcNode* next; } ShimAcNode;
static ShimAcNode* ac_head;
static long long ac_retired;
static int ac_lock;
static void ac_acquire(void) { while (__atomic_exchange_n(&ac_lock, 1, __ATOMIC_ACQUIRE)) {} }
static void ac_release(void) { __atomic_store_n(&ac_lock, 0, __ATOMIC_RELEASE); }

void salivo_ac_register(long long* count) {
    ShimAcNode* n = (ShimAcNode*)malloc(sizeof(ShimAcNode));
    if (!n) return;
    n->count = count;
    ac_acquire();
    n->next = ac_head;
    ac_head = n;
    ac_release();
}

void salivo_ac_unregister(long long* count) {
    ac_acquire();
    for (ShimAcNode** p = &ac_head; *p; p = &(*p)->next) {
        if ((*p)->count == count) {
            ShimAcNode* n = *p;
            *p = n->next;
            ac_retired += __atomic_load_n(count, __ATOMIC_RELAXED);
            free(n);
            break;
        }
    }
    ac_release();
}

long long salivo_ac_sum(void) {
    ac_acquire();
    long long sum = ac_retired;
    for (ShimAcNode* n = ac_head; n; n = n->next) sum += __atomic_load_n(n->count, __ATOMIC_RELAXED);
    ac_release();
    return sum;
}

#ifdef __wasm__
/* No threads on wasm32 (natively salivo_task_runtime.c defines the hooks) */
void salivo_thread_hooks(void* enter, void* exit_fn) { (void)enter; (void)exit_fn; }
#endif

/* ---- outln/out output: flush stdout alone (fflush(NULL) walks every open stream on each line) ---- */
#ifdef __wasm__
int printf(const char* f, ...);
void salivo_flush_stdout(void) {}
void salivo_out_str(const char* s) { printf("%s", s); }
#else
#include <stdio.h>
void salivo_flush_stdout(void) { fflush(stdout); }
void salivo_out_str(const char* s) { fputs(s, stdout); fflush(stdout); }
/* 0 while every write to stdout arrived, else -1: the stream keeps its error mark */
long long salivo_stdout_check(void) { return fflush(stdout) == 0 && !ferror(stdout) ? 0 : -1; }
#endif

/* ---- Panic backtraces: with SALIVO_BACKTRACE set (and not "0"), a panic, failed assertion,
   overflow or out-of-bounds index prints the call stack to stderr before the program exits.
   Windows: RtlCaptureStackBackTrace (unwind info), named by dbghelp from the PDB (functions and
   lines; Kiln and lld write one under sf -g), else from the image's COFF symbol table (Kiln
   executables carry one unless stripped). Linux: the unwind tables (.eh_frame) on x86-64, else the
   frame-pointer chain (Kiln keeps x29), named from /proc/self/exe's .symtab. macOS: backtrace(). ---- */
#if defined(__wasm__)
void salivo_panic_trace(void) {}
#else
/* Kiln's linkers know the functions below that read the environment, open a file, load a DLL or end the process by
   name: under --deny those uses are the runtime's, not the program's (lkOwnUse, leOwnSecs, lmOwnSec). So each one stays
   static, noinline and without parameters, and names what it touches itself. Never give one a parameter or a value
   the program can set. */
/* Every panic comes through salivo_panic_trace before it ends the process. The async runtime's hook does not return when the
   panicking task is one that may end alone (a web request): it leaves the task. */
static void (*shim_panic_hook)(void) = 0;
void salivo_c_set_panic_hook(long long p) { shim_panic_hook = (void (*)(void))(size_t)p; }
static void shim_panic_leave(void) { if (shim_panic_hook) shim_panic_hook(); }

static __attribute__((noinline)) int shim_bt_wanted(void) {
    const char* e = getenv("SALIVO_BACKTRACE");
    return e && *e && strcmp(e, "0") != 0;
}
#if defined(_WIN32)
#include <windows.h>
typedef struct {
    DWORD SizeOfStruct, TypeIndex;
    DWORD64 Reserved[2];
    DWORD Index, Size;
    DWORD64 ModBase;
    DWORD Flags;
    DWORD64 Value, Address;
    DWORD Register, Scope, Tag, NameLen, MaxNameLen;
    char Name[256];
} ShimSymInfo;
typedef struct { DWORD SizeOfStruct; void* Key; DWORD LineNumber; char* FileName; DWORD64 Address; } ShimLineInfo;
typedef DWORD (WINAPI *ShimSymSetOptions)(DWORD);
typedef BOOL (WINAPI *ShimSymInitialize)(HANDLE, const char*, BOOL);
typedef BOOL (WINAPI *ShimSymFromAddr)(HANDLE, DWORD64, DWORD64*, void*);
typedef BOOL (WINAPI *ShimSymGetLine)(HANDLE, DWORD64, DWORD*, void*);

/* Opens this executable, read-only (exempt under --deny fs, see shim_bt_wanted) */
static __attribute__((noinline)) FILE* shim_open_self(void) {
    WCHAR path[MAX_PATH];
    DWORD n = GetModuleFileNameW(NULL, path, MAX_PATH);
    if (n == 0 || n >= MAX_PATH) return NULL; /* a truncated path would name another file */
    return _wfopen(path, L"rb");
}

typedef struct {
    ShimSymSetOptions setOptions;
    ShimSymInitialize initialize;
    ShimSymFromAddr fromAddr;
    ShimSymGetLine getLine;
} ShimDbghelp;

/* dbghelp.dll from System32 only, never one beside the program or in the current directory, and the four functions a
   backtrace calls (exempt under --deny dynload, see shim_bt_wanted). All NULL when it does not load. */
static __attribute__((noinline)) ShimDbghelp shim_dbghelp(void) {
    ShimDbghelp d = {NULL, NULL, NULL, NULL};
    HMODULE dh = LoadLibraryExA("dbghelp.dll", NULL, LOAD_LIBRARY_SEARCH_SYSTEM32);
    if (dh) {
        d.setOptions = (ShimSymSetOptions)(void*)GetProcAddress(dh, "SymSetOptions");
        d.initialize = (ShimSymInitialize)(void*)GetProcAddress(dh, "SymInitialize");
        d.fromAddr = (ShimSymFromAddr)(void*)GetProcAddress(dh, "SymFromAddr");
        d.getLine = (ShimSymGetLine)(void*)GetProcAddress(dh, "SymGetLineFromAddr64");
    }
    return d;
}

/* The nearest function at or below rva in the executable's COFF symbol table (section 1, .text) */
static int shim_coff_name(unsigned long long rva, char* out, size_t n, unsigned long long* disp) {
    FILE* f = shim_open_self();
    if (!f) return 0;
    unsigned char h[64];
    int found = 0;
    unsigned int lfanew = 0, symptr = 0, nsym = 0, va1 = 0;
    unsigned short nsec = 0, opt = 0;
    if (fread(h, 1, 64, f) == 64) {
        lfanew = h[60] | h[61] << 8 | h[62] << 16 | (unsigned)h[63] << 24;
        unsigned char ph[24];
        if (fseek(f, (long)lfanew, SEEK_SET) == 0 && fread(ph, 1, 24, f) == 24) {
            nsec = (unsigned short)(ph[6] | ph[7] << 8);
            symptr = ph[12] | ph[13] << 8 | ph[14] << 16 | (unsigned)ph[15] << 24;
            nsym = ph[16] | ph[17] << 8 | ph[18] << 16 | (unsigned)ph[19] << 24;
            opt = (unsigned short)(ph[20] | ph[21] << 8);
            unsigned char sh[40];
            if (nsec > 0 && fseek(f, (long)(lfanew + 24 + opt), SEEK_SET) == 0 && fread(sh, 1, 40, f) == 40) {
                va1 = sh[12] | sh[13] << 8 | sh[14] << 16 | (unsigned)sh[15] << 24;
            }
        }
    }
    if (symptr && nsym && va1) {
        size_t symBytes = (size_t)nsym * 18;
        unsigned char* syms = (unsigned char*)malloc(symBytes + 4);
        unsigned int strSize = 0;
        if (syms && fseek(f, (long)symptr, SEEK_SET) == 0 && fread(syms, 1, symBytes + 4, f) == symBytes + 4) {
            strSize = syms[symBytes] | syms[symBytes + 1] << 8 | syms[symBytes + 2] << 16 | (unsigned)syms[symBytes + 3] << 24;
            char* strs = (char*)malloc(strSize + 1);
            if (strs && fseek(f, (long)(symptr + symBytes), SEEK_SET) == 0 && fread(strs, 1, strSize, f) == strSize) {
                strs[strSize] = 0;
                unsigned long long best = 0;
                long bestIdx = -1;
                for (unsigned int i = 0; i < nsym; i++) {
                    unsigned char* s = syms + 18 * (size_t)i;
                    unsigned int value = s[8] | s[9] << 8 | s[10] << 16 | (unsigned)s[11] << 24;
                    short sec = (short)(s[12] | s[13] << 8);
                    unsigned short type = (unsigned short)(s[14] | s[15] << 8);
                    unsigned long long a = (unsigned long long)va1 + value;
                    if (sec == 1 && type == 32 && a <= rva && (bestIdx < 0 || a >= best)) { best = a; bestIdx = (long)i; }
                    i += s[17];
                }
                if (bestIdx >= 0) {
                    unsigned char* s = syms + 18 * (size_t)bestIdx;
                    if (s[0] == 0 && s[1] == 0 && s[2] == 0 && s[3] == 0) {
                        unsigned int o = s[4] | s[5] << 8 | s[6] << 16 | (unsigned)s[7] << 24;
                        snprintf(out, n, "%s", o < strSize ? strs + o : "?");
                    } else {
                        snprintf(out, n, "%.8s", (const char*)s);
                    }
                    *disp = rva - best;
                    found = 1;
                }
            }
            free(strs);
        }
        free(syms);
    }
    fclose(f);
    return found;
}

void salivo_panic_trace(void) {
    if (!shim_bt_wanted()) { shim_panic_leave(); return; }
    void* pcs[64];
    USHORT n = RtlCaptureStackBackTrace(1, 64, pcs, NULL);
    HANDLE proc = GetCurrentProcess();
    ShimDbghelp dbg = shim_dbghelp();
    ShimSymFromAddr fromAddr = dbg.fromAddr;
    ShimSymGetLine getLine = dbg.getLine;
    if (dbg.setOptions) dbg.setOptions(0x2 | 0x10);     /* SYMOPT_UNDNAME | SYMOPT_LOAD_LINES */
    if (!dbg.initialize || !dbg.initialize(proc, NULL, TRUE)) { fromAddr = NULL; getLine = NULL; }
    unsigned long long base = (unsigned long long)(size_t)GetModuleHandleA(NULL);
    fflush(stdout);
    fputs("stack backtrace:\n", stderr);
    for (USHORT i = 0; i < n; i++) {
        unsigned long long pc = (unsigned long long)(size_t)pcs[i];
        ShimSymInfo si;
        memset(&si, 0, sizeof si);
        si.SizeOfStruct = 88;
        si.MaxNameLen = sizeof si.Name - 1;
        DWORD64 disp = 0;
        char name[300];
        unsigned long long cdisp = 0;
        if (fromAddr && fromAddr(proc, pc, &disp, &si) && si.Name[0]) {
            ShimLineInfo li;
            DWORD ld = 0;
            memset(&li, 0, sizeof li);
            li.SizeOfStruct = sizeof li;
            if (getLine && getLine(proc, pc - 1, &ld, &li) && li.FileName) {
                fprintf(stderr, "  %2u: %s+0x%llx at %s:%lu\n", (unsigned)i, si.Name, (unsigned long long)disp, li.FileName, (unsigned long)li.LineNumber);
            } else {
                fprintf(stderr, "  %2u: %s+0x%llx\n", (unsigned)i, si.Name, (unsigned long long)disp);
            }
        } else if (pc >= base && shim_coff_name(pc - base, name, sizeof name, &cdisp)) {
            fprintf(stderr, "  %2u: %s+0x%llx\n", (unsigned)i, name, cdisp);
        } else {
            fprintf(stderr, "  %2u: 0x%llx\n", (unsigned)i, pc);
        }
    }
    fflush(stderr);
    shim_panic_leave();
}
#elif defined(__APPLE__)
#include <execinfo.h>
void salivo_panic_trace(void) {
    if (!shim_bt_wanted()) { shim_panic_leave(); return; }
    void* pcs[64];
    int n = backtrace(pcs, 64);
    fflush(stdout);
    fputs("stack backtrace:\n", stderr);
    if (n > 1) backtrace_symbols_fd(pcs + 1, n - 1, 2);
    shim_panic_leave();
}
#else
/* /proc/self/exe's .symtab: function symbols (address, size, name), read once per panic */
typedef struct { unsigned long long addr, size; unsigned int name; } ShimFn;

static unsigned long long shim_rd(const unsigned char* p, int n) {
    unsigned long long v = 0;
    for (int i = n - 1; i >= 0; i--) v = v << 8 | p[i];
    return v;
}

static unsigned char* shim_read_at(FILE* f, unsigned long long off, unsigned long long n) {
    unsigned char* b = (unsigned char*)malloc((size_t)n + 1);
    if (!b) return NULL;
    if (fseek(f, (long)off, SEEK_SET) != 0 || fread(b, 1, (size_t)n, f) != (size_t)n) { free(b); return NULL; }
    b[n] = 0;
    return b;
}

/* Opens this executable, read-only (exempt under --deny fs, see shim_bt_wanted) */
static __attribute__((noinline)) FILE* shim_open_self(void) {
    return fopen("/proc/self/exe", "rb");
}

/* A frame of the walk: where it goes on in its function, and the registers there that lead to its caller */
typedef struct { unsigned long long pc, sp, fp; } ShimFrame;

#if defined(__x86_64__)
#include <elf.h>
#include <sys/auxv.h>
/* The caller of frame f by the unwind tables (.eh_frame, found through its sorted index .eh_frame_hdr): Kiln's functions
   have no frame pointer. Only rsp and rbp are followed. 1: f is the caller now; 0: no table covers f->pc; -1: the walk ends
   (nobody called this function, or its table needs more: an expression, another base register). */
static unsigned long long shim_uleb(const unsigned char** q) {
    unsigned long long v = 0;
    int s = 0;
    unsigned char b;
    do {
        b = *(*q)++;
        if (s < 64) v |= (unsigned long long)(b & 127) << s;
        s += 7;
    } while (b & 128);
    return v;
}

static long long shim_sleb(const unsigned char** q) {
    const unsigned char* from = *q;
    unsigned long long v = shim_uleb(q);
    long n = (long)(*q - from);
    if (((*q)[-1] & 64) && 7 * n < 64) v |= ~0ULL << (7 * n);
    return (long long)v;
}

static const unsigned char* shim_eh_index(void) {
    const Elf64_Phdr* ph = (const Elf64_Phdr*)getauxval(AT_PHDR);
    unsigned long n = getauxval(AT_PHNUM);
    unsigned long long bias = 0;
    for (unsigned long i = 0; ph && i < n; i++) {
        if (ph[i].p_type == PT_PHDR) bias = (unsigned long long)(size_t)ph - ph[i].p_vaddr;
    }
    for (unsigned long i = 0; ph && i < n; i++) {
        if (ph[i].p_type == PT_GNU_EH_FRAME) return (const unsigned char*)(size_t)(bias + ph[i].p_vaddr);
    }
    return NULL;
}

/* The state while a table's instructions run: the CFA as register + offset, and where the caller's rbp is (0: still in rbp) */
typedef struct { unsigned long long reg; long long off, fpAt; } ShimCfa;

static int shim_cfa_run(const unsigned char* q, const unsigned char* end, unsigned long long at, unsigned long long pc,
                        unsigned long long code, long long data, ShimCfa* c, const ShimCfa* first) {
    ShimCfa kept[8];
    int n = 0;
    while (q < end) {
        unsigned char op = *q++;
        unsigned long long r = op & 63;
        switch (op >> 6) {
        case 1: at += r * code; break;
        case 2: { long long v = (long long)shim_uleb(&q) * data; if (r == 6) c->fpAt = v; break; }
        case 3: if (r == 6) c->fpAt = first->fpAt; break;
        default:
            switch (op) {
            case 0: break;                                                                 /* nop */
            case 2: at += shim_rd(q, 1) * code; q += 1; break;                             /* advance_loc1, 2, 4 */
            case 3: at += shim_rd(q, 2) * code; q += 2; break;
            case 4: at += shim_rd(q, 4) * code; q += 4; break;
            case 5: { r = shim_uleb(&q); long long v = (long long)shim_uleb(&q) * data; if (r == 6) c->fpAt = v; break; }
            case 6: r = shim_uleb(&q); if (r == 6) c->fpAt = first->fpAt; break;           /* restore_extended */
            case 7: if (shim_uleb(&q) == 16) return 0; break;                              /* undefined: nobody called _start */
            case 8: r = shim_uleb(&q); if (r == 6) c->fpAt = 0; break;                     /* same_value */
            case 10: if (n == 8) return 0; kept[n++] = *c; break;                          /* remember_state, restore_state */
            case 11: if (n == 0) return 0; *c = kept[--n]; break;
            case 12: c->reg = shim_uleb(&q); c->off = (long long)shim_uleb(&q); break;     /* def_cfa, _register, _offset */
            case 13: c->reg = shim_uleb(&q); break;
            case 14: c->off = (long long)shim_uleb(&q); break;
            case 46: shim_uleb(&q); break;                                                 /* GNU_args_size */
            default: return 0;
            }
        }
        if (at > pc) break;
    }
    return 1;
}

static int shim_unwind(const unsigned char* hdr, ShimFrame* f) {
    /* version 1, then the encodings that every linker writes: pcrel sdata4, udata4, datarel sdata4 */
    if (!hdr || hdr[0] != 1 || hdr[1] != 0x1b || hdr[2] != 3 || hdr[3] != 0x3b) return 0;
    unsigned long long pc = f->pc - 1;      /* inside the call */
    long long want = (long long)(pc - (unsigned long long)(size_t)hdr);
    size_t lo = 0, hi = (size_t)shim_rd(hdr + 8, 4);
    const unsigned char* tab = hdr + 12;
    while (lo < hi) {
        size_t mid = (lo + hi) / 2;
        if ((long long)(int)shim_rd(tab + 8 * mid, 4) <= want) lo = mid + 1; else hi = mid;
    }
    if (lo == 0) return 0;
    const unsigned char* fde = hdr + (long long)(int)shim_rd(tab + 8 * (lo - 1) + 4, 4);
    const unsigned char* fdeEnd = fde + 4 + shim_rd(fde, 4);
    const unsigned char* cie = fde + 4 - shim_rd(fde + 4, 4);
    const unsigned char* cieEnd = cie + 4 + shim_rd(cie, 4);
    if (cie[8] != 1 || cie[9] != 'z') return 0;
    const unsigned char* aug = cie + 10;
    const unsigned char* q = aug;
    while (*q++) {}
    unsigned long long code = shim_uleb(&q);
    long long data = shim_sleb(&q);
    if (*q++ != 16) return 0;
    unsigned long long augLen = shim_uleb(&q);
    const unsigned char* cieProg = q + augLen;
    int enc = 0;
    for (; *aug; aug++) {
        if (*aug == 'R') enc = *q++;
        else if (*aug == 'L') q++;
        else if (*aug == 'P') { int e = *q++ & 15; q += e == 0 || e == 4 || e == 12 ? 8 : e == 2 || e == 10 ? 2 : 4; }
    }
    if (enc != 0x1b) return 0;
    unsigned long long start = (unsigned long long)(size_t)(fde + 8) + (unsigned long long)(long long)(int)shim_rd(fde + 8, 4);
    if (pc < start || pc - start >= shim_rd(fde + 12, 4)) return 0;
    q = fde + 16;
    augLen = shim_uleb(&q);
    q += augLen;
    ShimCfa c = {0, 0, 0}, first = {0, 0, 0};
    if (!shim_cfa_run(cieProg, cieEnd, 0, ~0ULL, code, data, &c, &first)) return -1;
    first = c;
    if (!shim_cfa_run(q, fdeEnd, start, pc, code, data, &c, &first)) return -1;
    if (c.reg != 7 && c.reg != 6) return -1;
    unsigned long long cfa = (c.reg == 7 ? f->sp : f->fp) + (unsigned long long)c.off;
    /* the stack only gets shorter on the way out, and by no more than a whole stack */
    if (cfa <= f->sp || cfa - f->sp > (8 << 20) || (cfa & 7) != 0) return -1;
    f->pc = *(unsigned long long*)(size_t)(cfa - 8);
    if (c.fpAt != 0) f->fp = *(unsigned long long*)(size_t)(cfa + (unsigned long long)c.fpAt);
    f->sp = cfa;
    return 1;
}
#else
static const unsigned char* shim_eh_index(void) { return NULL; }
static int shim_unwind(const unsigned char* hdr, ShimFrame* f) { (void)hdr; (void)f; return 0; }
#endif

void salivo_panic_trace(void) {
    if (!shim_bt_wanted()) { shim_panic_leave(); return; }
    ShimFn* fns = NULL;
    size_t nfn = 0;
    char* strs = NULL;
    long long bias = 0;
    FILE* f = shim_open_self();
    if (f) {
        unsigned char eh[64];
        if (fread(eh, 1, 64, f) == 64 && eh[4] == 2) {
            unsigned long long shoff = shim_rd(eh + 40, 8);
            unsigned int shnum = (unsigned int)shim_rd(eh + 60, 2);
            unsigned char* sh = shoff ? shim_read_at(f, shoff, 64ULL * shnum) : NULL;
            for (unsigned int i = 0; sh && i < shnum; i++) {
                unsigned char* s = sh + 64 * i;
                if (shim_rd(s + 4, 4) == 2) {
                    unsigned long long off = shim_rd(s + 24, 8), size = shim_rd(s + 32, 8);
                    unsigned int link = (unsigned int)shim_rd(s + 40, 4);
                    unsigned char* st = link < shnum ? sh + 64 * link : NULL;
                    unsigned char* sy = shim_read_at(f, off, size);
                    if (st) strs = (char*)shim_read_at(f, shim_rd(st + 24, 8), shim_rd(st + 32, 8));
                    if (sy && strs) {
                        size_t n = (size_t)(size / 24);
                        fns = (ShimFn*)malloc(sizeof(ShimFn) * (n + 1));
                        for (size_t k = 0; fns && k < n; k++) {
                            unsigned char* e = sy + 24 * k;
                            if ((e[4] & 15) == 2 && shim_rd(e + 8, 8) != 0) {
                                fns[nfn].addr = shim_rd(e + 8, 8);
                                fns[nfn].size = shim_rd(e + 16, 8);
                                fns[nfn].name = (unsigned int)shim_rd(e, 4);
                                if (strcmp(strs + fns[nfn].name, "salivo_panic_trace") == 0) {
                                    bias = (long long)((unsigned long long)(size_t)&salivo_panic_trace - fns[nfn].addr);
                                }
                                nfn++;
                            }
                        }
                    }
                    free(sy);
                }
            }
            free(sh);
        }
        fclose(f);
    }
    fflush(stdout);
    fputs("stack backtrace:\n", stderr);
    void** self = (void**)__builtin_frame_address(0);
    const unsigned char* hdr = shim_eh_index();
    ShimFrame f1 = {(unsigned long long)(size_t)self[1], (unsigned long long)(size_t)(self + 2), (unsigned long long)(size_t)self[0]};
    unsigned long long low = f1.sp;
    for (int i = 0; i < 64 && f1.pc != 0; i++) {
        unsigned long long pc = f1.pc;
        const char* name = NULL;
        unsigned long long best = 0;
        for (size_t k = 0; k < nfn; k++) {
            unsigned long long a = fns[k].addr + (unsigned long long)bias;
            if (a <= pc - 1 && a >= best && pc - 1 - a < (fns[k].size ? fns[k].size : 4096)) { best = a; name = strs + fns[k].name; }
        }
        if (name) fprintf(stderr, "  %2d: %s+0x%llx\n", i, name, pc - best);
        else fprintf(stderr, "  %2d: 0x%llx\n", i, pc);
        int up = shim_unwind(hdr, &f1);
        if (up < 0) break;
        if (up == 0) {
            /* no table: a frame that hangs on the frame pointer (every one of arm64, and code built with rbp) */
            if (f1.fp < f1.sp || f1.fp - low > (8 << 20) || (f1.fp & 7) != 0) break;
            void** at = (void**)(size_t)f1.fp;
            f1.pc = (unsigned long long)(size_t)at[1];
            f1.sp = f1.fp + 16;
            f1.fp = (unsigned long long)(size_t)at[0];
        }
    }
    fflush(stderr);
    free(fns);
    free(strs);
    shim_panic_leave();
}
#endif
#endif

/* ---- Fatal stack overflow: the program's `main` calls salivo_fatal_init first. A stack overflow
   prints "fatal runtime error: stack overflow" to stderr and exits with code 134 on every target
   (the default is a silent crash). Windows: a vectored exception handler for EXCEPTION_STACK_OVERFLOW.
   Linux: a SIGSEGV handler on an alternate stack that recognises a fault near the stack pointer; any
   other SIGSEGV keeps its default action. Threads other than the main one keep the default. ---- */
#if defined(__wasm__)
void salivo_fatal_init(void) {}
#elif defined(_WIN32)
#include <windows.h>
/* Ends this process with code 134 (exempt under --deny process, see shim_bt_wanted) */
static __attribute__((noinline)) void shim_overflow_exit(void) {
    TerminateProcess(GetCurrentProcess(), 134);
}
static LONG WINAPI shim_overflow_handler(EXCEPTION_POINTERS* ep) {
    if (ep->ExceptionRecord->ExceptionCode == EXCEPTION_STACK_OVERFLOW) {
        static const char msg[] = "fatal runtime error: stack overflow\n";
        DWORD w;
        WriteFile(GetStdHandle(STD_ERROR_HANDLE), msg, (DWORD)(sizeof msg - 1), &w, NULL);
        shim_overflow_exit();
    }
    return EXCEPTION_CONTINUE_SEARCH;
}
void salivo_fatal_init(void) {
    ULONG guarantee = 32768; /* stack left for the handler once the guard page is hit */
    SetThreadStackGuarantee(&guarantee);
    AddVectoredExceptionHandler(1, shim_overflow_handler);
}
#elif defined(__linux__)
#include <signal.h>
#include <ucontext.h>
#include <unistd.h>
static void shim_segv_handler(int sig, siginfo_t* si, void* ctx) {
    unsigned long long sp = 0;
    ucontext_t* uc = (ucontext_t*)ctx;
#if defined(__x86_64__)
    sp = (unsigned long long)uc->uc_mcontext.gregs[REG_RSP];
#elif defined(__aarch64__)
    sp = (unsigned long long)uc->uc_mcontext.sp;
#else
    (void)uc;
#endif
    unsigned long long addr = (unsigned long long)(size_t)si->si_addr;
    /* a fault within 64 KB around the stack pointer is the stack running into its guard page */
    if (sp && addr + 65536ULL >= sp && addr <= sp + 65536ULL) {
        static const char msg[] = "fatal runtime error: stack overflow\n";
        if (write(2, msg, sizeof msg - 1)) {}
        _exit(134);
    }
    signal(sig, SIG_DFL);
}
void salivo_fatal_init(void) {
    static char altstack[65536];
    stack_t ss;
    ss.ss_sp = altstack;
    ss.ss_size = sizeof altstack;
    ss.ss_flags = 0;
    if (sigaltstack(&ss, NULL) != 0) return;
    struct sigaction sa;
    memset(&sa, 0, sizeof sa);
    sa.sa_sigaction = shim_segv_handler;
    sa.sa_flags = SA_SIGINFO | SA_ONSTACK | SA_NODEFER | SA_RESETHAND;
    sigemptyset(&sa.sa_mask);
    sigaction(SIGSEGV, &sa, NULL);
}
#else
void salivo_fatal_init(void) {}
#endif

/* Float `%` is C fmod (the result has the dividend's sign): both backends call this. wasm32 has no libm here,
   so it truncates the quotient (exact below 2^53 / |y|). */
#ifdef __wasm__
double salivo_fmod(double a, double b) {
    if (b == 0.0 || a != a || b != b) { return 0.0 / 0.0; }
    double q = a / b;
    long long t = (long long)q;
    return a - (double)t * b;
}
#else
#include <math.h>
double salivo_fmod(double a, double b) { return fmod(a, b); }
#endif

/* Kiln's portable vector loops pick a variant by the CPU level this returns: 1 SSE2, 2 AVX2,
   3 AVX-512 (F, BW, VL), each only when the OS saves its registers. A function with such loops calls
   it once on entry, so the answer is cached here. No environment read: that would give every
   vectorized program the `env` capability. */
long long salivo_cpu_level(void) {
    static long long cached = 0;
    if (cached) { return cached; }
    long long lv = 1;
#if defined(__x86_64__) || defined(_M_X64)
    unsigned int a, b, c, d, lo, hi;
    __asm__ volatile("cpuid" : "=a"(a), "=b"(b), "=c"(c), "=d"(d) : "a"(1), "c"(0));
    if ((c & (1u << 27)) && (c & (1u << 28))) { /* OSXSAVE, AVX */
        __asm__ volatile("xgetbv" : "=a"(lo), "=d"(hi) : "c"(0));
        __asm__ volatile("cpuid" : "=a"(a), "=b"(b), "=c"(c), "=d"(d) : "a"(7), "c"(0));
        if ((lo & 6) == 6 && (b & (1u << 5))) { lv = 2; }
        /* AVX-512 F (16), DQ (17: vpmullq of i64 lanes), BW (30), VL (31); opmask and zmm state saved by the OS */
        if (lv == 2 && (lo & 0xE0) == 0xE0 && (b & (1u << 16)) && (b & (1u << 17)) && (b & (1u << 30)) && (b & (1u << 31))) { lv = 3; }
    }
#endif
    cached = lv;
    return lv;
}
