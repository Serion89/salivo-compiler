# SPDX-License-Identifier: FSL-1.1-Apache-2.0
"""Sampling profiler for Windows x64 executables (no admin, no debugger attach).

    python sample.py [--after=S] [--before=S] [--top=N] [--stacks] EXE [args...]

Runs EXE with the current environment and samples its main thread (SuspendThread /
GetThreadContext), naming addresses with dbghelp from the PDB next to the exe (`sf build -g`).
Prints the hottest functions by self time. --focus=NAME (repeatable, implies --stacks) splits
the time under NAME by its direct callees; --callers=NAME splits it by the calling line. --stacks also walks each sample's stack (StackWalk64)
and prints inclusive time per function and, for samples in runtime code (strlen, memcpy, the
allocator, ntdll), the first caller that has a source line: where that runtime time comes from.
--after/--before keep only the samples taken in that time window.
"""
import collections, ctypes, ctypes.wintypes as W, os, subprocess, sys, time

k32 = ctypes.WinDLL('kernel32', use_last_error=True)
dbg = ctypes.WinDLL('dbghelp', use_last_error=True)


class SYMBOL_INFO(ctypes.Structure):
    _fields_ = [('SizeOfStruct', W.ULONG), ('TypeIndex', W.ULONG), ('Reserved', ctypes.c_uint64 * 2),
                ('Index', W.ULONG), ('Size', W.ULONG), ('ModBase', ctypes.c_uint64), ('Flags', W.ULONG),
                ('Value', ctypes.c_uint64), ('Address', ctypes.c_uint64), ('Register', W.ULONG),
                ('Scope', W.ULONG), ('Tag', W.ULONG), ('NameLen', W.ULONG), ('MaxNameLen', W.ULONG),
                ('Name', ctypes.c_char * 512)]


class ADDRESS64(ctypes.Structure):
    _fields_ = [('Offset', ctypes.c_uint64), ('Segment', W.WORD), ('Mode', ctypes.c_int)]


class STACKFRAME64(ctypes.Structure):
    _fields_ = [('AddrPC', ADDRESS64), ('AddrReturn', ADDRESS64), ('AddrFrame', ADDRESS64),
                ('AddrStack', ADDRESS64), ('AddrBStore', ADDRESS64), ('FuncTableEntry', ctypes.c_void_p),
                ('Params', ctypes.c_uint64 * 4), ('Far', W.BOOL), ('Virtual', W.BOOL),
                ('Reserved', ctypes.c_uint64 * 3), ('KdHelp', ctypes.c_byte * 512)]


class IMAGEHLP_LINE64(ctypes.Structure):
    _fields_ = [('SizeOfStruct', W.DWORD), ('Key', ctypes.c_void_p), ('LineNumber', W.DWORD),
                ('FileName', ctypes.c_char_p), ('Address', ctypes.c_uint64)]


dbg.SymFromAddr.argtypes = [W.HANDLE, ctypes.c_uint64, ctypes.POINTER(ctypes.c_uint64), ctypes.POINTER(SYMBOL_INFO)]
dbg.SymGetLineFromAddr64.argtypes = [W.HANDLE, ctypes.c_uint64, ctypes.POINTER(W.DWORD), ctypes.POINTER(IMAGEHLP_LINE64)]
dbg.SymInitializeW.argtypes = [W.HANDLE, W.LPCWSTR, W.BOOL]
dbg.SymRefreshModuleList.argtypes = [W.HANDLE]
dbg.SymFunctionTableAccess64.restype = ctypes.c_void_p
dbg.SymFunctionTableAccess64.argtypes = [W.HANDLE, ctypes.c_uint64]
dbg.SymGetModuleBase64.restype = ctypes.c_uint64
dbg.SymGetModuleBase64.argtypes = [W.HANDLE, ctypes.c_uint64]
dbg.StackWalk64.argtypes = [W.DWORD, W.HANDLE, W.HANDLE, ctypes.POINTER(STACKFRAME64), ctypes.c_void_p,
                            ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p]
FTA = ctypes.cast(dbg.SymFunctionTableAccess64, ctypes.c_void_p)
GMB = ctypes.cast(dbg.SymGetModuleBase64, ctypes.c_void_p)
k32.OpenThread.restype = W.HANDLE
k32.OpenProcess.restype = W.HANDLE
k32.GetThreadContext.argtypes = [W.HANDLE, ctypes.c_void_p]

CTX_SIZE = 1232
CONTEXT_FULL = 0x10000B


def main_thread_id(pid):
    class TE32(ctypes.Structure):
        _fields_ = [('dwSize', W.DWORD), ('cntUsage', W.DWORD), ('th32ThreadID', W.DWORD),
                    ('th32OwnerProcessID', W.DWORD), ('tpBasePri', W.LONG), ('tpDeltaPri', W.LONG), ('dwFlags', W.DWORD)]
    snap = k32.CreateToolhelp32Snapshot(4, 0)
    te = TE32()
    te.dwSize = ctypes.sizeof(TE32)
    ok = k32.Thread32First(snap, ctypes.byref(te))
    while ok:
        if te.th32OwnerProcessID == pid:
            k32.CloseHandle(snap)
            return te.th32ThreadID
        ok = k32.Thread32Next(snap, ctypes.byref(te))
    k32.CloseHandle(snap)
    return 0


def stack(proc, th, ctx, depth):
    sf = STACKFRAME64()
    sf.AddrPC.Offset = ctypes.c_uint64.from_address(ctx + 0xF8).value
    sf.AddrStack.Offset = ctypes.c_uint64.from_address(ctx + 0x98).value
    sf.AddrFrame.Offset = ctypes.c_uint64.from_address(ctx + 0xA0).value
    for a in (sf.AddrPC, sf.AddrStack, sf.AddrFrame):
        a.Mode = 3
    pcs = []
    while len(pcs) < depth and dbg.StackWalk64(0x8664, proc, th, ctypes.byref(sf), ctx, None, FTA, GMB, None):
        if sf.AddrPC.Offset == 0:
            break
        pcs.append(sf.AddrPC.Offset)
    return tuple(pcs)


def main():
    after, before, top, stacks, focus, callers, args = 0.0, 1e9, 25, False, [], [], sys.argv[1:]
    while args and args[0].startswith('--'):
        k, _, v = args.pop(0).partition('=')
        if k == '--after': after = float(v)
        if k == '--before': before = float(v)
        if k == '--top': top = int(v)
        if k == '--stacks': stacks = True
        if k == '--focus': focus.append(v); stacks = True
        if k == '--callers': callers.append(v); stacks = True
    exe = os.path.abspath(args[0])
    p = subprocess.Popen([exe] + args[1:], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    start = time.time()
    proc = k32.OpenProcess(0x1F0FFF, False, p.pid)
    tid = 0
    while not tid and p.poll() is None:
        tid = main_thread_id(p.pid)
    th = k32.OpenThread(0x001A, False, tid)  # SUSPEND_RESUME | GET_CONTEXT | QUERY_INFORMATION
    raw = ctypes.create_string_buffer(CTX_SIZE + 16)
    ctx = (ctypes.addressof(raw) + 15) & ~15
    samples = []
    sym_ready = False
    while p.poll() is None:
        t = time.time() - start
        if not sym_ready and t > 0.3:
            dbg.SymInitializeW(proc, os.path.dirname(exe), True)
            sym_ready = True
        if after <= t <= before and sym_ready and k32.SuspendThread(th) != 0xFFFFFFFF:
            ctypes.memset(ctx, 0, CTX_SIZE)
            ctypes.c_uint32.from_address(ctx + 0x30).value = CONTEXT_FULL
            if k32.GetThreadContext(th, ctx):
                if stacks:
                    samples.append(stack(proc, th, ctx, 48))
                else:
                    samples.append((ctypes.c_uint64.from_address(ctx + 0xF8).value,))
            k32.ResumeThread(th)
        time.sleep(0.001)
    if not sym_ready:
        dbg.SymInitializeW(proc, os.path.dirname(exe), True)
    dbg.SymRefreshModuleList(proc)
    names, lines = {}, {}

    def name(pc):
        if pc not in names:
            si = SYMBOL_INFO()
            si.SizeOfStruct = ctypes.sizeof(SYMBOL_INFO) - 512
            si.MaxNameLen = 511
            disp = ctypes.c_uint64()
            names[pc] = si.Name.decode() if dbg.SymFromAddr(proc, pc, ctypes.byref(disp), ctypes.byref(si)) else hex(pc)
        return names[pc]

    def line(pc):
        if pc not in lines:
            ln = IMAGEHLP_LINE64()
            ln.SizeOfStruct = ctypes.sizeof(IMAGEHLP_LINE64)
            d = W.DWORD()
            lines[pc] = ''
            if dbg.SymGetLineFromAddr64(proc, pc - 1, ctypes.byref(d), ctypes.byref(ln)):
                lines[pc] = '%s:%d' % (os.path.basename(ln.FileName.decode('utf-8', 'replace')), ln.LineNumber)
        return lines[pc]

    n = len([s for s in samples if s]) or 1
    print('%d samples, %.1fs, exit %d' % (n, time.time() - start, p.returncode))
    self_t = collections.Counter(name(s[0]) for s in samples if s)
    print('-- self')
    for nm, c in self_t.most_common(top):
        print('%5.1f%% %6d  %s' % (100.0 * c / n, c, nm))
    if not stacks:
        return
    incl, origin = collections.Counter(), collections.Counter()
    for s in samples:
        if not s:
            continue
        for nm in {name(pc) for pc in s}:
            incl[nm] += 1
        # runtime leaf: charge the first frame with a source line
        for pc in s[1:]:
            where = line(pc)
            if where:
                origin['%s (%s) <- %s' % (name(pc), where, name(s[0]))] += 1
                break
    print('-- inclusive')
    for nm, c in incl.most_common(top):
        print('%5.1f%% %6d  %s' % (100.0 * c / n, c, nm))
    for f in focus:
        # time under f, split by f's direct callee (inclusive)
        sub = collections.Counter()
        for s in samples:
            nm = [name(pc) for pc in s]
            if f in nm:
                i = nm.index(f)
                sub[nm[i - 1] if i > 0 else '(self)'] += 1
        print('-- under %s' % f)
        for nm, c in sub.most_common(top):
            print('%5.1f%% %6d  %s' % (100.0 * c / n, c, nm))
    for f in callers:
        # time under f, split by the line that called it
        sub = collections.Counter()
        for s in samples:
            nm = [name(pc) for pc in s]
            if f in nm:
                i = nm.index(f)
                sub['%s (%s)' % (nm[i + 1], line(s[i + 1])) if i + 1 < len(s) else '(root)'] += 1
        print('-- callers of %s' % f)
        for nm, c in sub.most_common(top):
            print('%5.1f%% %6d  %s' % (100.0 * c / n, c, nm))
    print('-- first source frame (line) <- leaf')
    for nm, c in origin.most_common(top):
        print('%5.1f%% %6d  %s' % (100.0 * c / n, c, nm))


if __name__ == '__main__':
    main()
