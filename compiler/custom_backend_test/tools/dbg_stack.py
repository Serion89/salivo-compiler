# SPDX-License-Identifier: FSL-1.1-Apache-2.0
"""Phase 4 debugger gate (Windows): the call stack dbghelp, the engine WinDbg and Visual Studio's
native debugger share, reconstructs at a crash.

    python compiler/custom_backend_test/tools/dbg_stack.py EXE [--expect=f1,f2,...] [--lines] [-- ARGS...]

Runs EXE under the Win32 debug API, stops at the first exception other than the loader breakpoint,
and walks the faulting thread with StackWalk64 (unwind info from .pdata, symbols from the PDB or the
image's COFF symbol table). Prints one line per frame: module!function+offset [file:line].
--expect checks that consecutive frames carry these names, in order, from the first frame named
like the first one; --lines that each of them
also has a source line. Exit 0 when the checks pass.
"""
import ctypes
import os
import subprocess
import sys
from ctypes import wintypes as W

k32 = ctypes.WinDLL("kernel32", use_last_error=True)
dbg = ctypes.WinDLL("dbghelp", use_last_error=True)

DEBUG_ONLY_THIS_PROCESS = 2
EXCEPTION_DEBUG_EVENT, CREATE_PROCESS_DEBUG_EVENT, CREATE_THREAD_DEBUG_EVENT = 1, 3, 2
EXIT_PROCESS_DEBUG_EVENT, LOAD_DLL_DEBUG_EVENT = 5, 6
DBG_CONTINUE, DBG_EXCEPTION_NOT_HANDLED = 0x00010002, 0x80010001
SYMOPT_UNDNAME, SYMOPT_DEFERRED_LOADS, SYMOPT_LOAD_LINES = 0x2, 0x4, 0x10


class STARTUPINFO(ctypes.Structure):
    _fields_ = [("cb", W.DWORD), ("lpReserved", W.LPWSTR), ("lpDesktop", W.LPWSTR), ("lpTitle", W.LPWSTR),
                ("dwX", W.DWORD), ("dwY", W.DWORD), ("dwXSize", W.DWORD), ("dwYSize", W.DWORD),
                ("dwXCountChars", W.DWORD), ("dwYCountChars", W.DWORD), ("dwFillAttribute", W.DWORD),
                ("dwFlags", W.DWORD), ("wShowWindow", W.WORD), ("cbReserved2", W.WORD),
                ("lpReserved2", ctypes.c_void_p), ("hStdInput", W.HANDLE), ("hStdOutput", W.HANDLE),
                ("hStdError", W.HANDLE)]


class PROCESS_INFORMATION(ctypes.Structure):
    _fields_ = [("hProcess", W.HANDLE), ("hThread", W.HANDLE), ("dwProcessId", W.DWORD), ("dwThreadId", W.DWORD)]


class ADDRESS64(ctypes.Structure):
    _fields_ = [("Offset", ctypes.c_uint64), ("Segment", W.WORD), ("Mode", ctypes.c_int)]


class STACKFRAME64(ctypes.Structure):
    _fields_ = [("AddrPC", ADDRESS64), ("AddrReturn", ADDRESS64), ("AddrFrame", ADDRESS64),
                ("AddrStack", ADDRESS64), ("AddrBStore", ADDRESS64), ("FuncTableEntry", ctypes.c_void_p),
                ("Params", ctypes.c_uint64 * 4), ("Far", W.BOOL), ("Virtual", W.BOOL),
                ("Reserved", ctypes.c_uint64 * 3), ("KdHelp", ctypes.c_byte * 512)]


class SYMBOL_INFO(ctypes.Structure):
    _fields_ = [("SizeOfStruct", W.ULONG), ("TypeIndex", W.ULONG), ("Reserved", ctypes.c_uint64 * 2),
                ("Index", W.ULONG), ("Size", W.ULONG), ("ModBase", ctypes.c_uint64), ("Flags", W.ULONG),
                ("Value", ctypes.c_uint64), ("Address", ctypes.c_uint64), ("Register", W.ULONG),
                ("Scope", W.ULONG), ("Tag", W.ULONG), ("NameLen", W.ULONG), ("MaxNameLen", W.ULONG),
                ("Name", ctypes.c_char * 512)]


class IMAGEHLP_LINE64(ctypes.Structure):
    _fields_ = [("SizeOfStruct", W.DWORD), ("Key", ctypes.c_void_p), ("LineNumber", W.DWORD),
                ("FileName", ctypes.c_char_p), ("Address", ctypes.c_uint64)]


class IMAGEHLP_MODULE64(ctypes.Structure):
    _fields_ = [("SizeOfStruct", W.DWORD), ("BaseOfImage", ctypes.c_uint64), ("ImageSize", W.DWORD),
                ("TimeDateStamp", W.DWORD), ("CheckSum", W.DWORD), ("NumSyms", W.DWORD), ("SymType", ctypes.c_int),
                ("ModuleName", ctypes.c_char * 32), ("ImageName", ctypes.c_char * 256),
                ("LoadedImageName", ctypes.c_char * 256), ("LoadedPdbName", ctypes.c_char * 256),
                ("CVSig", W.DWORD), ("CVData", ctypes.c_char * 780), ("PdbSig", W.DWORD), ("PdbSig70", ctypes.c_byte * 16),
                ("PdbAge", W.DWORD), ("PdbUnmatched", W.BOOL), ("DbgUnmatched", W.BOOL), ("LineNumbers", W.BOOL),
                ("GlobalSymbols", W.BOOL), ("TypeInfo", W.BOOL), ("SourceIndexed", W.BOOL), ("Publics", W.BOOL),
                ("MachineType", W.DWORD), ("Reserved", W.DWORD)]


SYMTYPES = {0: "none", 1: "coff", 2: "codeview", 3: "pdb", 4: "export", 5: "deferred", 6: "sym", 7: "dia", 8: "virtual"}

dbg.SymFunctionTableAccess64.restype = ctypes.c_void_p
dbg.SymFunctionTableAccess64.argtypes = [W.HANDLE, ctypes.c_uint64]
dbg.SymGetModuleBase64.restype = ctypes.c_uint64
dbg.SymGetModuleBase64.argtypes = [W.HANDLE, ctypes.c_uint64]
dbg.StackWalk64.argtypes = [W.DWORD, W.HANDLE, W.HANDLE, ctypes.POINTER(STACKFRAME64), ctypes.c_void_p,
                            ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p]
dbg.SymFromAddr.argtypes = [W.HANDLE, ctypes.c_uint64, ctypes.POINTER(ctypes.c_uint64), ctypes.POINTER(SYMBOL_INFO)]
dbg.SymGetLineFromAddr64.argtypes = [W.HANDLE, ctypes.c_uint64, ctypes.POINTER(W.DWORD), ctypes.POINTER(IMAGEHLP_LINE64)]
dbg.SymGetModuleInfo64.argtypes = [W.HANDLE, ctypes.c_uint64, ctypes.POINTER(IMAGEHLP_MODULE64)]
dbg.SymInitializeW.argtypes = [W.HANDLE, W.LPCWSTR, W.BOOL]
k32.GetThreadContext.argtypes = [W.HANDLE, ctypes.c_void_p]
k32.WaitForDebugEvent.argtypes = [ctypes.c_void_p, W.DWORD]
k32.ContinueDebugEvent.argtypes = [W.DWORD, W.DWORD, W.DWORD]
k32.TerminateProcess.argtypes = [W.HANDLE, W.UINT]
FTA = ctypes.cast(dbg.SymFunctionTableAccess64, ctypes.c_void_p)
GMB = ctypes.cast(dbg.SymGetModuleBase64, ctypes.c_void_p)


def u64(buf, off):
    return int.from_bytes(bytes(buf[off:off + 8]), "little")


def u32(buf, off):
    return int.from_bytes(bytes(buf[off:off + 4]), "little")


def walk(proc, thread, exe_dir):
    dbg.SymSetOptions(SYMOPT_UNDNAME | SYMOPT_LOAD_LINES)
    if not dbg.SymInitializeW(proc, exe_dir, True):
        sys.exit("SymInitialize failed: %d" % ctypes.get_last_error())
    raw = (ctypes.c_byte * (1232 + 16))()
    ctx = (ctypes.addressof(raw) + 15) & ~15
    ctypes.memset(ctx, 0, 1232)
    ctypes.c_uint32.from_address(ctx + 0x30).value = 0x10000B          # CONTEXT_FULL (AMD64)
    if not k32.GetThreadContext(thread, ctx):
        sys.exit("GetThreadContext failed: %d" % ctypes.get_last_error())
    sf = STACKFRAME64()
    sf.AddrPC.Offset = ctypes.c_uint64.from_address(ctx + 0xF8).value
    sf.AddrStack.Offset = ctypes.c_uint64.from_address(ctx + 0x98).value
    sf.AddrFrame.Offset = ctypes.c_uint64.from_address(ctx + 0xA0).value
    for a in (sf.AddrPC, sf.AddrStack, sf.AddrFrame):
        a.Mode = 3                                                       # AddrModeFlat
    frames = []
    seen_types = {}
    for _ in range(64):
        if not dbg.StackWalk64(0x8664, proc, thread, ctypes.byref(sf), ctx, None, FTA, GMB, None):
            break
        pc = sf.AddrPC.Offset
        if pc == 0:
            break
        mod = IMAGEHLP_MODULE64()
        mod.SizeOfStruct = ctypes.sizeof(IMAGEHLP_MODULE64)
        mname = "?"
        if dbg.SymGetModuleInfo64(proc, pc, ctypes.byref(mod)):
            mname = mod.ModuleName.decode()
            seen_types[mname] = SYMTYPES.get(mod.SymType, str(mod.SymType))
        si = SYMBOL_INFO()
        si.SizeOfStruct = 88
        si.MaxNameLen = 500
        disp = ctypes.c_uint64(0)
        name = None
        if dbg.SymFromAddr(proc, pc, ctypes.byref(disp), ctypes.byref(si)):
            name = si.Name.decode("utf-8", "replace")
        line = IMAGEHLP_LINE64()
        line.SizeOfStruct = ctypes.sizeof(IMAGEHLP_LINE64)
        ld = W.DWORD(0)
        where = None
        # return addresses point after the call: look the line up one byte back for outer frames
        q = pc if not frames else pc - 1
        if dbg.SymGetLineFromAddr64(proc, q, ctypes.byref(ld), ctypes.byref(line)):
            where = "%s:%d" % (line.FileName.decode("utf-8", "replace"), line.LineNumber)
        frames.append((mname, name, disp.value, where, pc))
    return frames, seen_types


def run(exe, argv):
    si = STARTUPINFO()
    si.cb = ctypes.sizeof(si)
    pi = PROCESS_INFORMATION()
    cmdline = subprocess.list2cmdline([exe] + argv)
    if not k32.CreateProcessW(None, ctypes.create_unicode_buffer(cmdline), None, None, False,
                              DEBUG_ONLY_THIS_PROCESS, None, None, ctypes.byref(si), ctypes.byref(pi)):
        sys.exit("CreateProcess failed: %d" % ctypes.get_last_error())
    threads = {pi.dwThreadId: pi.hThread}
    ev = (ctypes.c_ubyte * 256)()
    code = None
    while True:
        if not k32.WaitForDebugEvent(ctypes.addressof(ev), 30000):
            k32.TerminateProcess(pi.hProcess, 1)
            sys.exit("timed out waiting for an exception")
        kind, pid, tid = u32(ev, 0), u32(ev, 4), u32(ev, 8)
        status = DBG_CONTINUE
        if kind == CREATE_THREAD_DEBUG_EVENT:
            threads[tid] = u64(ev, 16)
        elif kind == EXCEPTION_DEBUG_EVENT:
            code = u32(ev, 16)
            if code in (0x80000003, 0x4000001F):                          # loader breakpoint (native, wow64)
                pass
            elif code == 0x406D1388 or code < 0x80000000:                 # thread naming, debug output
                status = DBG_EXCEPTION_NOT_HANDLED
            else:
                frames, types = walk(pi.hProcess, threads[tid], os.path.dirname(exe))
                k32.TerminateProcess(pi.hProcess, 1)
                k32.ContinueDebugEvent(pid, tid, DBG_CONTINUE)
                return code, frames, types
        elif kind == EXIT_PROCESS_DEBUG_EVENT:
            sys.exit("process exited (code %d) without an exception" % u32(ev, 16))
        k32.ContinueDebugEvent(pid, tid, status)


def main():
    own = sys.argv[1:]
    argv = []
    if "--" in own:
        argv = own[own.index("--") + 1:]
        own = own[:own.index("--")]
    args = [a for a in own if not a.startswith("--")]
    expect = []
    for a in own:
        if a.startswith("--expect="):
            expect = [x for x in a.split("=", 1)[1].split(",") if x]
    want_lines = "--lines" in own
    exe = os.path.abspath(args[0])
    code, frames, types = run(exe, argv)
    print("exception 0x%08X; symbols: %s" % (code, ", ".join("%s=%s" % kv for kv in types.items())))
    for i, (mod, name, disp, where, pc) in enumerate(frames):
        print("  #%-2d %s!%s+0x%x%s" % (i, mod, name or ("0x%x" % pc), disp, "  [" + where + "]" if where else ""))
    # the expected names must appear as consecutive frames, starting at the first frame named
    # expect[0] (frames inside the C runtime or std can sit above it)
    bad = []
    base = next((i for i, fr in enumerate(frames) if expect and fr[1] == expect[0]), None)
    if expect and base is None:
        bad.append("no frame is %s" % expect[0])
    for k, want in enumerate(expect if base is not None else []):
        i = base + k
        if i >= len(frames) or frames[i][1] != want:
            bad.append("frame %d is %s, expected %s" % (i, frames[i][1] if i < len(frames) else "missing", want))
        elif want_lines and not frames[i][3]:
            bad.append("frame %d (%s) has no source line" % (i, want))
    for b in bad:
        print("FAIL " + b)
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
