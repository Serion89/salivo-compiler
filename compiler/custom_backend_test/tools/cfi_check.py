# SPDX-License-Identifier: FSL-1.1-ALv2
"""Checks the unwind tables of an x86-64 Linux program while it runs (needs no gdb):

    python cfi_check.py EXE [--steps=N] [--from=FUNCTION] [--only=f1,f2,...] [--quiet] [-- ARGS...]

The program runs to FUNCTION (main) and from there one instruction at a time (ptrace). A list of the calls that are open is kept beside it: where the return
address of each lies, and what rbx, rbp and r12 to r15 held when it was made. At every instruction of a function that has an
FDE in .eh_frame, prologue and epilogue included, the row of that FDE must lead to exactly this return address and give
these six registers back. That is what gdb, perf and a panic's backtrace rely on. Prints each function's first mistake; exit
code 0 when there is none. --steps: stop after so many instructions (default 300000)."""
import bisect
import ctypes
import os
import signal
import struct
import sys

SAVED = {3: 'rbx', 6: 'rbp', 12: 'r12', 13: 'r13', 14: 'r14', 15: 'r15'}
FIELDS = ('r15 r14 r13 r12 rbp rbx r11 r10 r9 r8 rax rcx rdx rsi rdi orig_rax rip cs eflags rsp ss fs_base gs_base ds es fs gs').split()
DWARF = {0: 'rax', 1: 'rdx', 2: 'rcx', 3: 'rbx', 4: 'rsi', 5: 'rdi', 6: 'rbp', 7: 'rsp', 8: 'r8', 9: 'r9', 10: 'r10', 11: 'r11', 12: 'r12',
         13: 'r13', 14: 'r14', 15: 'r15'}


class Regs(ctypes.Structure):
    _fields_ = [(n, ctypes.c_ulonglong) for n in FIELDS]


class Elf:
    def __init__(self, path):
        self.d = d = open(path, 'rb').read()
        shoff, = struct.unpack_from('<Q', d, 0x28)
        n, names = struct.unpack_from('<HH', d, 0x3C)
        heads = [struct.unpack_from('<IIQQQQIIQQ', d, shoff + 64 * i) for i in range(n)]
        text = lambda t, o: d[t[4] + o:d.index(b'\0', t[4] + o)].decode()
        self.sec = {text(heads[names], h[0]): h for h in heads}
        self.funcs = []
        for h in heads:
            if h[1] == 2:
                for k in range(h[5] // 24):
                    nm, info, _, _, value, size = struct.unpack_from('<IBBHQQ', d, h[4] + 24 * k)
                    if info & 15 == 2 and value:
                        self.funcs.append((value, size, text(heads[h[6]], nm)))
        self.funcs.sort()
        self.starts = [f[0] for f in self.funcs]
        self.fdes = []
        h = self.sec['.eh_frame']
        self.eh(d[h[4]:h[4] + h[5]], h[3])
        self.fdes.sort(key=lambda f: f[0])
        self.fstarts = [f[0] for f in self.fdes]
        self.rows = {}

    def name(self, pc):
        k = bisect.bisect_right(self.starts, pc) - 1
        return self.funcs[k][2] if k >= 0 and pc < self.funcs[k][0] + max(self.funcs[k][1], 1) else hex(pc)

    def eh(self, b, base):
        cies, p = {}, 0
        while p + 4 <= len(b):
            n, = struct.unpack_from('<I', b, p)
            if n == 0:
                p += 4
                continue
            end, ident = p + 4 + n, struct.unpack_from('<I', b, p + 4)[0]
            if ident == 0:
                q = b.index(b'\0', p + 9)
                aug, q = b[p + 9:q].decode(), q + 1
                code, q = uleb(b, q)
                data, q = sleb(b, q)
                ra, q = (b[q], q + 1) if b[p + 8] == 1 else uleb(b, q)
                enc, signal_frame = 0, 'S' in aug
                if aug[:1] == 'z':
                    ln, q = uleb(b, q)
                    e = q
                    for c in aug[1:]:
                        if c == 'R':
                            enc = b[e]
                            e += 1
                        elif c == 'L':
                            e += 1
                        elif c == 'P':
                            e += 1 + {0: 8, 3: 4, 4: 8, 11: 4, 12: 8}[b[e] & 15]
                    q += ln
                cies[p] = (code, data, ra, enc, b[q:end], signal_frame)
            else:
                cie = cies[p + 4 - ident]
                fmt, size = {0: ('<Q', 8), 3: ('<I', 4), 4: ('<Q', 8), 11: ('<i', 4), 12: ('<q', 8)}[cie[3] & 15]
                start, = struct.unpack_from(fmt, b, p + 8)
                if cie[3] & 0x70 == 0x10:
                    start += base + p + 8
                length, = struct.unpack_from(fmt, b, p + 8 + size)
                ln, q = uleb(b, p + 8 + 2 * size)
                self.fdes.append((start, length, cie, b[q + ln:end]))
            p = end

    def row(self, pc):
        """(rule of the CFA, rules of the registers) at pc, or None where no FDE covers it"""
        if pc not in self.rows:
            k = bisect.bisect_right(self.fstarts, pc) - 1
            f = self.fdes[k] if k >= 0 else (0, 0)
            self.rows[pc] = run(f[2], f[3], f[0], pc) if f[0] <= pc < f[0] + f[1] else None
        return self.rows[pc]


def uleb(b, q):
    v = s = 0
    while True:
        v |= (b[q] & 127) << s
        s += 7
        q += 1
        if b[q - 1] < 128:
            return v, q


def sleb(b, q):
    v, e = uleb(b, q)
    return (v - (1 << 7 * (e - q)) if b[e - 1] & 64 else v), e


def run(cie, prog, start, pc):
    """the rules at pc: the CIE's instructions, then the FDE's up to pc"""
    code, data = cie[0], cie[1]
    cfa, regs, stack = None, {}, []
    first = None
    for b in (cie[4], prog):
        q, at = 0, start
        while q < len(b):
            op = b[q]
            q += 1
            low = op & 63
            if op >> 6 == 1:
                at += low * code
            elif op >> 6 == 2:
                v, q = uleb(b, q)
                regs[low] = v * data
            elif op >> 6 == 3:
                regs[low] = (first or {}).get(low)
            elif op in (2, 3, 4):
                size = 1 << (op - 2)
                at += int.from_bytes(b[q:q + size], 'little') * code
                q += size
            elif op == 5:
                r, q = uleb(b, q)
                v, q = uleb(b, q)
                regs[r] = v * data
            elif op in (6, 7, 8):
                r, q = uleb(b, q)
                regs[r] = (first or {}).get(r) if op == 6 else 'undefined' if op == 7 else None
            elif op == 9:
                r, q = uleb(b, q)
                v, q = uleb(b, q)
                regs[r] = ('register', v)
            elif op == 10:
                stack.append((cfa, dict(regs)))
            elif op == 11:
                cfa, regs = stack.pop()
            elif op == 12:
                r, q = uleb(b, q)
                v, q = uleb(b, q)
                cfa = (r, v)
            elif op == 13:
                r, q = uleb(b, q)
                cfa = (r, cfa[1])
            elif op == 14:
                v, q = uleb(b, q)
                cfa = (cfa[0], v)
            elif op == 15:
                n, q = uleb(b, q)
                cfa, q = 'expression', q + n
            elif op in (16, 22):
                r, q = uleb(b, q)
                n, q = uleb(b, q)
                regs[r], q = 'expression', q + n
            elif op == 46:
                _, q = uleb(b, q)
            elif op != 0:
                raise SystemExit('unknown CFA instruction %d' % op)
            if at > pc:
                break
        if first is None:
            first = dict(regs)
    return cfa, regs


def main():
    args = sys.argv[1:]
    rest = args[args.index('--') + 1:] if '--' in args else []
    args = args[:args.index('--')] if '--' in args else args
    opt = dict(a[2:].split('=', 1) if '=' in a else (a[2:], '1') for a in args if a.startswith('--'))
    exe = [a for a in args if not a.startswith('--')][0]
    steps, only = int(opt.get('steps', 300000)), opt.get('only')
    only = only.split(',') if only else None
    elf = Elf(exe)
    libc = ctypes.CDLL(None, use_errno=True)
    libc.ptrace.argtypes = [ctypes.c_long, ctypes.c_long, ctypes.c_void_p, ctypes.c_void_p]
    pid = os.fork()
    if pid == 0:
        null = os.open(os.devnull, os.O_RDWR)
        for fd in (0, 1, 2):
            os.dup2(null, fd)
        libc.ptrace(0, 0, None, None)       # TRACEME
        os.execv(exe, [exe, *rest])
    os.waitpid(pid, 0)
    mem = os.open('/proc/%d/mem' % pid, os.O_RDONLY)
    word = lambda a: int.from_bytes(os.pread(mem, 8, a), 'little')
    regs = Regs()
    get = lambda: libc.ptrace(12, pid, None, ctypes.byref(regs))
    calls, bad, checked, n, codes, seen = [], {}, {}, 0, {}, {}
    entry = [f[0] for f in elf.funcs if f[2] == opt.get('from', 'main')]
    if not entry:
        raise SystemExit('no function %s' % opt.get('from', 'main'))
    # a breakpoint there; the call that led there is the first of the list
    old = word(entry[0])
    libc.ptrace(4, pid, ctypes.c_void_p(entry[0]), ctypes.c_void_p(old & ~255 | 0xCC))
    libc.ptrace(7, pid, None, None)
    if not os.WIFSTOPPED(os.waitpid(pid, 0)[1]):
        raise SystemExit('the program ended before that function')
    libc.ptrace(4, pid, ctypes.c_void_p(entry[0]), ctypes.c_void_p(old))
    get()
    regs.rip = entry[0]
    libc.ptrace(13, pid, None, ctypes.byref(regs))
    calls.append((regs.rsp, 0, {r: getattr(regs, nm) for r, nm in SAVED.items()}))
    low = min(s[3] for s in elf.sec.values() if s[2] & 4)
    high = max(s[3] + s[5] for s in elf.sec.values() if s[2] & 4)
    end = 'after %d instructions' % steps
    while n < steps:
        pc, sp = regs.rip, regs.rsp
        # the epilogue's mistakes show only at their own instructions: a loop's body is looked at a few times, then left alone
        if low <= pc < high and calls and seen.get(pc, 0) < 6:
            seen[pc] = seen.get(pc, 0) + 1
            row = elf.row(pc)
            if row and row[0] != 'expression':
                name = elf.name(pc)
                want = calls[-1]
                cfa = getattr(regs, DWARF[row[0][0]]) + row[0][1]
                err = None
                if cfa != want[0] + 8:
                    err = 'the CFA is %d bytes off' % (cfa - want[0] - 8)
                else:
                    for r, nm in SAVED.items():
                        rule = row[1].get(r)
                        if rule in ('undefined', 'expression') or isinstance(rule, tuple):
                            continue
                        got = getattr(regs, nm) if rule is None else word(cfa + rule)
                        if got != want[2][r]:
                            err = '%s is lost' % nm
                            break
                checked[name] = checked.get(name, 0) + 1
                if err and name not in bad and (not only or name in only):
                    bad[name] = '%s+%d: %s' % (name, pc - elf.starts[bisect.bisect_right(elf.starts, pc) - 1], err)
        if pc not in codes:
            codes[pc] = os.pread(mem, 8, pc)
        if libc.ptrace(9, pid, None, None) != 0:
            break
        _, st = os.waitpid(pid, 0)
        n += 1
        while os.WIFSTOPPED(st) and os.WSTOPSIG(st) != signal.SIGTRAP:
            # (a signal of the program's own: it is passed on, and a handler would start a new list of calls)
            libc.ptrace(9, pid, None, ctypes.c_void_p(os.WSTOPSIG(st)))
            _, st = os.waitpid(pid, 0)
        if not os.WIFSTOPPED(st):
            end = 'the program ended with %s' % (os.WEXITSTATUS(st) if os.WIFEXITED(st) else 'signal %d' % os.WTERMSIG(st))
            pid = 0
            break
        get()
        c = codes[pc]
        if regs.rsp == sp - 8 and (c[0] == 0xE8 or c[0] == 0xFF and c[1] >> 3 & 7 == 2 or c[0] & 0xF0 == 0x40 and c[1] == 0xFF and c[2] >> 3 & 7 == 2):
            calls.append((regs.rsp, 0, {r: getattr(regs, nm) for r, nm in SAVED.items()}))
        else:
            while calls and calls[-1][0] < regs.rsp and (c[0] in (0xC3, 0xC2) or c[:2] == b'\xF3\xC3'):
                calls.pop()
    if pid:
        os.kill(pid, signal.SIGKILL)
        os.waitpid(pid, 0)
    for k in sorted(bad):
        print('FAIL ' + bad[k])
    if 'quiet' not in opt or bad:
        print('%s: %d instructions, %s; %d functions checked, %d wrong' % (os.path.basename(exe), n, end, len(checked), len(bad)))
    sys.exit(1 if bad else 0)


if __name__ == '__main__':
    main()
