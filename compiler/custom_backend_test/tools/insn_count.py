# SPDX-License-Identifier: FSL-1.1-ALv2
"""Counts the instructions a Kiln executable runs in Kiln-compiled functions.

    python insn_count.py X.exe --funcs FUNCS.txt [--cert X.json] [-- args]

FUNCS.txt lists the Kiln functions, one name per line (check-obj --funcs prints KFUNC lines; those are
accepted too). Their addresses come from the executable's COFF symbol table. The process is started
under the debugger; when `main` is reached the main thread is single-stepped and every executed
instruction whose RIP lies in a Kiln function is counted. On entering any other code (a call into C) a
hardware breakpoint (DR0) is set at the return address and the thread runs free until it hits, so
instructions in C code are not counted, and calls into C are. With --cert the measured counts are
compared with the certificate's `instructions` bound: exit 1 when measured > bound. Windows x64 only.
"""
import bisect
import ctypes
import json
import struct
import sys
from ctypes import wintypes

k32 = ctypes.WinDLL("kernel32", use_last_error=True)

CREATE_PROCESS, CREATE_THREAD, EXIT_PROCESS, EXCEPTION = 3, 2, 5, 1
DBG_CONTINUE, DBG_NOT_HANDLED = 0x10002, 0x80010001
EXC_BREAKPOINT, EXC_SINGLE_STEP = 0x80000003, 0x80000004
CTX_FLAGS = 0x100013          # control + integer + debug registers
TF = 0x100
DEBUG_PROCESS_ONLY_THIS = 0x2


class CONTEXT(ctypes.Structure):
    _fields_ = [("P1Home", ctypes.c_uint64), ("P2Home", ctypes.c_uint64), ("P3Home", ctypes.c_uint64),
                ("P4Home", ctypes.c_uint64), ("P5Home", ctypes.c_uint64), ("P6Home", ctypes.c_uint64),
                ("ContextFlags", ctypes.c_uint32), ("MxCsr", ctypes.c_uint32),
                ("SegCs", ctypes.c_uint16), ("SegDs", ctypes.c_uint16), ("SegEs", ctypes.c_uint16),
                ("SegFs", ctypes.c_uint16), ("SegGs", ctypes.c_uint16), ("SegSs", ctypes.c_uint16),
                ("EFlags", ctypes.c_uint32),
                ("Dr0", ctypes.c_uint64), ("Dr1", ctypes.c_uint64), ("Dr2", ctypes.c_uint64),
                ("Dr3", ctypes.c_uint64), ("Dr6", ctypes.c_uint64), ("Dr7", ctypes.c_uint64),
                ("Rax", ctypes.c_uint64), ("Rcx", ctypes.c_uint64), ("Rdx", ctypes.c_uint64),
                ("Rbx", ctypes.c_uint64), ("Rsp", ctypes.c_uint64), ("Rbp", ctypes.c_uint64),
                ("Rsi", ctypes.c_uint64), ("Rdi", ctypes.c_uint64), ("R8", ctypes.c_uint64),
                ("R9", ctypes.c_uint64), ("R10", ctypes.c_uint64), ("R11", ctypes.c_uint64),
                ("R12", ctypes.c_uint64), ("R13", ctypes.c_uint64), ("R14", ctypes.c_uint64),
                ("R15", ctypes.c_uint64), ("Rip", ctypes.c_uint64),
                ("Rest", ctypes.c_ubyte * (1232 - 0x100))]


assert ctypes.sizeof(CONTEXT) == 1232


class DEBUG_EVENT(ctypes.Structure):
    _fields_ = [("code", wintypes.DWORD), ("pid", wintypes.DWORD), ("tid", wintypes.DWORD),
                ("pad", wintypes.DWORD), ("u", ctypes.c_ubyte * 176)]


class STARTUPINFO(ctypes.Structure):
    _fields_ = [("cb", wintypes.DWORD), ("lpReserved", wintypes.LPWSTR), ("lpDesktop", wintypes.LPWSTR),
                ("lpTitle", wintypes.LPWSTR), ("dwX", wintypes.DWORD), ("dwY", wintypes.DWORD),
                ("dwXSize", wintypes.DWORD), ("dwYSize", wintypes.DWORD), ("dwXCountChars", wintypes.DWORD),
                ("dwYCountChars", wintypes.DWORD), ("dwFillAttribute", wintypes.DWORD),
                ("dwFlags", wintypes.DWORD), ("wShowWindow", wintypes.WORD), ("cbReserved2", wintypes.WORD),
                ("lpReserved2", ctypes.c_void_p), ("hStdInput", wintypes.HANDLE),
                ("hStdOutput", wintypes.HANDLE), ("hStdError", wintypes.HANDLE)]


class PROCESS_INFORMATION(ctypes.Structure):
    _fields_ = [("hProcess", wintypes.HANDLE), ("hThread", wintypes.HANDLE), ("pid", wintypes.DWORD),
                ("tid", wintypes.DWORD)]


k32.OpenThread.restype = wintypes.HANDLE
k32.OpenThread.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
k32.GetThreadContext.argtypes = [wintypes.HANDLE, ctypes.c_void_p]
k32.SetThreadContext.argtypes = [wintypes.HANDLE, ctypes.c_void_p]
k32.ReadProcessMemory.argtypes = [wintypes.HANDLE, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_size_t,
                                  ctypes.POINTER(ctypes.c_size_t)]
k32.CloseHandle.argtypes = [wintypes.HANDLE]
k32.WriteProcessMemory.argtypes = k32.ReadProcessMemory.argtypes
k32.FlushInstructionCache.argtypes = [wintypes.HANDLE, ctypes.c_void_p, ctypes.c_size_t]


def symbols(path):
    """(name, rva) of every symbol in the executable's COFF symbol table, and the .text end RVA."""
    d = open(path, "rb").read()
    pe = struct.unpack_from("<I", d, 0x3C)[0]
    nsec, = struct.unpack_from("<H", d, pe + 6)
    ptr, n = struct.unpack_from("<II", d, pe + 12)
    osz, = struct.unpack_from("<H", d, pe + 20)
    secs = []
    for i in range(nsec):
        h = pe + 24 + osz + 40 * i
        vs, va = struct.unpack_from("<II", d, h + 8)
        secs.append((va, vs))
    st = ptr + 18 * n
    out, i = [], 0
    while i < n:
        e = ptr + 18 * i
        if d[e:e + 4] == b"\0\0\0\0":
            off, = struct.unpack_from("<I", d, e + 4)
            name = d[st + off:d.index(b"\0", st + off)].decode()
        else:
            name = d[e:e + 8].rstrip(b"\0").decode()
        val, sec, typ, cls, na = struct.unpack_from("<IhHBB", d, e + 8)
        if sec > 0 and typ == 0x20:
            out.append((name, secs[sec - 1][0] + val, secs[sec - 1][0] + secs[sec - 1][1]))
        i += 1 + na
    return out


def kiln_ranges(path, names):
    syms = sorted(symbols(path), key=lambda s: s[1])
    ranges = []
    for k, (name, rva, secend) in enumerate(syms):
        if name in names:
            end = syms[k + 1][1] if k + 1 < len(syms) and syms[k + 1][1] <= secend else secend
            ranges.append((rva, end))
    return ranges, {n: r for n, r, _ in syms}


def get_ctx(th):
    raw = ctypes.create_string_buffer(ctypes.sizeof(CONTEXT) + 16)
    addr = (ctypes.addressof(raw) + 15) & ~15
    ctx = CONTEXT.from_address(addr)
    ctx.ContextFlags = CTX_FLAGS
    if not k32.GetThreadContext(th, ctypes.byref(ctx)):
        raise OSError("GetThreadContext failed")
    return ctx, raw


def set_ctx(th, ctx):
    if not k32.SetThreadContext(th, ctypes.byref(ctx)):
        raise OSError("SetThreadContext failed")


def trace(exe, names, args=()):
    """(instructions in Kiln functions, calls into C, error, exit code)"""
    ranges, syms = kiln_ranges(exe, names)
    if "main" not in syms or not ranges:
        raise SystemExit("insn_count: no Kiln functions (a stripped executable has no symbol table)")
    starts = [r[0] for r in ranges]
    ends = [r[1] for r in ranges]
    si, pi = STARTUPINFO(), PROCESS_INFORMATION()
    si.cb = ctypes.sizeof(si)
    cmd = ctypes.create_unicode_buffer(" ".join(['"' + exe + '"'] + list(args)))
    if not k32.CreateProcessW(None, cmd, None, None, False, DEBUG_PROCESS_ONLY_THIS, None, None,
                              ctypes.byref(si), ctypes.byref(pi)):
        raise OSError("CreateProcess failed %d" % ctypes.get_last_error())
    proc = pi.hProcess
    base = 0
    main_tid = pi.tid
    th = {}
    state = "boot"
    insns = ccalls = 0
    prev_kiln = False
    rsp0 = 0
    err = ""
    exit_code = None

    pending = []          # [address, original byte] of the armed breakpoint

    def poke(addr, value):
        old = ctypes.c_ubyte()
        n = ctypes.c_size_t()
        k32.ReadProcessMemory(proc, ctypes.c_void_p(addr), ctypes.byref(old), 1, ctypes.byref(n))
        new = ctypes.c_ubyte(value)
        k32.WriteProcessMemory(proc, ctypes.c_void_p(addr), ctypes.byref(new), 1, ctypes.byref(n))
        k32.FlushInstructionCache(proc, ctypes.c_void_p(addr), 1)
        return old.value

    def arm(addr):
        pending[:] = [addr, poke(addr, 0xCC)]

    def disarm():
        if pending:
            poke(pending[0], pending[1])
            del pending[:]

    def in_kiln(a):
        k = bisect.bisect_right(starts, a - base) - 1
        return k >= 0 and (a - base) < ends[k]

    def thread(tid):
        if tid not in th:
            th[tid] = k32.OpenThread(0x1FFFFF, False, tid)
        return th[tid]

    ev = DEBUG_EVENT()
    while True:
        if not k32.WaitForDebugEvent(ctypes.byref(ev), 0xFFFFFFFF):
            raise OSError("WaitForDebugEvent failed")
        cont = DBG_CONTINUE
        u = bytes(ev.u)
        if ev.code == CREATE_PROCESS:
            base, = struct.unpack_from("<Q", u, 24)
            hfile, = struct.unpack_from("<Q", u, 0)
            if hfile:
                k32.CloseHandle(hfile)
            th[ev.tid] = pi.hThread
        elif ev.code == EXIT_PROCESS:
            exit_code, = struct.unpack_from("<I", u, 0)
            break
        elif ev.code == EXCEPTION:
            code, = struct.unpack_from("<I", u, 0)
            if code == EXC_BREAKPOINT and state == "boot":
                # the loader breakpoint: stop at main's entry
                arm(base + syms["main"])
                state = "wait"
            elif (code == EXC_SINGLE_STEP or (code == EXC_BREAKPOINT and pending and
                                              struct.unpack_from("<Q", u, 16)[0] == pending[0]))                     and ev.tid == main_tid and state in ("wait", "trace"):
                t = thread(main_tid)
                ctx, raw = get_ctx(t)
                if code == EXC_BREAKPOINT:
                    ctx.Rip = pending[0]
                    disarm()
                if state == "wait":
                    rsp0 = ctx.Rsp
                    state = "trace"
                    prev_kiln = False
                rip = ctx.Rip
                ctx.EFlags &= ~TF
                if ctx.Rsp > rsp0 and not in_kiln(rip):
                    state = "done"
                elif in_kiln(rip):
                    insns += 1
                    prev_kiln = True
                    ctx.EFlags |= TF
                elif prev_kiln:
                    ret = ctypes.c_uint64()
                    n = ctypes.c_size_t()
                    k32.ReadProcessMemory(proc, ctypes.c_void_p(ctx.Rsp), ctypes.byref(ret), 8, ctypes.byref(n))
                    if not in_kiln(ret.value):
                        err = "call into C returns outside Kiln code (%#x)" % ret.value
                        state = "done"
                    else:
                        ccalls += 1
                        prev_kiln = False
                        arm(ret.value)
                else:
                    err = "lost the trace at %#x" % rip
                    state = "done"
                set_ctx(t, ctx)
            elif code in (EXC_BREAKPOINT, EXC_SINGLE_STEP):
                pass
            else:
                cont = DBG_NOT_HANDLED
                if state == "trace" and ev.tid == main_tid:
                    err = "exception %#x while tracing" % code
        k32.ContinueDebugEvent(ev.pid, ev.tid, cont)
    if state != "done" and not err:
        err = "main's exit was not seen (state %s)" % state
    for h in th.values():
        k32.CloseHandle(h)
    k32.CloseHandle(proc)
    return insns, ccalls, err, exit_code


def main():
    argv = sys.argv[1:]
    rest = []
    if "--" in argv:
        k = argv.index("--")
        argv, rest = argv[:k], argv[k + 1:]
    exe = argv[0]
    names = set()
    cert = None
    i = 1
    while i < len(argv):
        if argv[i] == "--funcs":
            for line in open(argv[i + 1], encoding="utf-8"):
                line = line.strip()
                names.add(line[6:] if line.startswith("KFUNC ") else line)
            i += 2
        elif argv[i] == "--cert":
            cert = json.load(open(argv[i + 1], encoding="utf-8"))["safety"]["instructions"]
            i += 2
        else:
            raise SystemExit("unknown option " + argv[i])
    insns, ccalls, err, code = trace(exe, names, rest)
    line = "measured %d instructions, %d calls into C (exit %s)" % (insns, ccalls, code)
    if err:
        print(line + "; TRACE ERROR: " + err)
        sys.exit(2)
    if cert is not None and cert["main"] is not None:
        # (a cpuid is counted apart, and single-stepped like the others)
        bound, cb = cert["main"] + (cert.get("cpuid") or 0), cert["cCalls"]
        print("%s; bound %d / %d ccalls %d / %d ratio %.3f" % (line, bound, insns, cb, ccalls, bound / max(insns, 1)))
        sys.exit(0 if insns <= bound and ccalls <= cb else 1)
    print(line)


if __name__ == "__main__":
    main()
