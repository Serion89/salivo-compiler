"""Phase 8, U3: generates tests/runtime_feat/rtstr_dead.sal and scratch/p8/u3/rtstr_dead_ref.c from one case list.

The string helpers rtconcat, rtpush, rtpushchar, rtreserve, rtclear, rtrepeat, rtpadstart/end, rtreplace, rtidentitystr,
rtfmtdebug, rtboolstr, rtcharstr, rtstrupper/lower and rtutf8* are not reachable from a Stage 3 program through an intrinsic, so
the old compiler cannot call them. The reference is the C runtime itself (the C file built as a program); the Salivo test
must print the same lines. Usage: python tests/runtime_feat/gen_rtstr_dead.py
Compare: build the C reference, run both, diff (see the report of D8.17-U3)."""
import os

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))

S = {  # name -> bytes as hex
    'empty': '', 'a': '61', 'abc': '616263', 'hello': '68656c6c6f', 'sp': '20', 'sp3': '202020',
    'esc': '61220a09' + '0d5c62', 'tab': '09', 'e2': 'c3a9', 'e3': 'e282ac', 'e4': 'f09f9880', 'mix': '61c3a9e282acf09f988062',
    'trunc2': 'c3', 'trunc3': 'e282', 'trunc4': 'f09f98', 'bad': '80', 'badlead': 'ff61', 'overlong': 'c080', 'c1': 'c141',
    'surr': 'eda080', 'toohigh': 'f4908080', 'f5': 'f5808080', 'e0short': 'e08080', 'f0short': 'f0808080', 'nonc': 'e2c2ac',
    'long': '41' * 70, 'pad1': '2d', 'pad2': '2d3d', 'from': '6c6c', 'to': '4c4c4c', 'dots': '2e2e',
    'rep': '6162616261', 'b': '62', 'abcabc': '616263616263', 'ab': '6162', 'abab': '61626162', 'aa': '6161', 'bb': '6262', 'abcd': '61626364', 'rep2': '6161', 'x': '78', 'z': '7a', 'ctl': '0102ff7f',
}
CPS = [0, 65, 127, 128, 2047, 2048, 55295, 55296, 57343, 57344, 65535, 65536, 1114111, 1114112, -1, 233, 8364, 128512, 4294967296]
INTS = [-5, -1, 0, 1, 2, 3, 5, 10, 70, 100]
cases = []  # (function, [args]) where arg is ('s', name) or ('i', value)
def add(fn, *args):
    cases.append((fn, list(args)))
names = ['empty', 'a', 'abc', 'hello', 'esc', 'e2', 'e3', 'e4', 'mix', 'trunc2', 'trunc3', 'trunc4', 'bad', 'badlead', 'ctl', 'long', 'sp3', 'tab']
for n in names:
    for fn in ('rtidentitystr', 'rtfmtdebug', 'rtclear', 'rtstrupper', 'rtstrlower', 'rtutf8count'):
        add(fn, ('s', n))
for a in ['empty', 'abc', 'e2', 'mix', 'long']:
    for b in ['empty', 'abc', 'e4', 'long']:
        add('rtconcat', ('s', a), ('s', b))
        add('rtpush', ('s', a), ('s', b))
for s in ['empty', 'abc', 'mix']:
    for cp in CPS:
        add('rtpushchar', ('s', s), ('i', cp))
for cp in CPS:
    add('rtcharstr', ('i', cp))
for v in [0, 1, -5, 2147483648]:
    add('rtboolstr', ('i', v))
for s in ['empty', 'abc', 'long']:
    for cap in [0, 2, 3, 10, 100, 1000]:
        add('rtreserve', ('s', s), ('i', cap))
for s in ['abc', 'e2']:
    for n in [-3, 0, 1, 2, 5]:
        add('rtrepeat', ('s', s), ('i', n))
for s in ['empty', 'abc', 'e2', 'long']:
    for target in [-1, 0, 3, 4, 7, 12, 80]:
        for pad in ['empty', 'pad1', 'pad2', 'e2']:
            add('rtpadstart', ('s', s), ('i', target), ('s', pad))
            add('rtpadend', ('s', s), ('i', target), ('s', pad))
for s, f, t in [('hello', 'from', 'to'), ('hello', 'from', 'empty'), ('hello', 'empty', 'to'), ('hello', 'x', 'to'), ('empty', 'from', 'to'),
                ('rep', 'a', 'x'), ('rep', 'b', 'empty'), ('rep', 'ab', 'abab'), ('rep2', 'a', 'aa'), ('rep2', 'aa', 'a'), ('mix', 'e2', 'x'),
                ('long', 'a', 'bb'), ('abc', 'abc', 'abcabc'), ('abc', 'abcd', 'x'), ('dots', 'dots', 'z'), ('hello', 'from', 'long')]:
    add('rtreplace', ('s', s), ('s', f), ('s', t))
# utf8 validity: the byte string as given, with its length, one byte too short and one too long (the NUL)
for n in ['empty', 'a', 'abc', 'e2', 'e3', 'e4', 'mix', 'trunc2', 'trunc3', 'trunc4', 'bad', 'badlead', 'overlong', 'c1', 'surr', 'toohigh', 'f5', 'e0short', 'f0short', 'nonc', 'ctl', 'long']:
    ln = len(S[n]) // 2
    for delta in (0, -1):
        if ln + delta >= 0:
            add('rtutf8valid', ('s', n), ('i', ln + delta))
add('rtutf8valid', ('s', 'abc'), ('i', -1))
for n in ['empty', 'abc', 'e2', 'mix', 'e4']:
    ln = len(S[n]) // 2
    for off in range(-1, ln + 3):
        add('rtutf8bound', ('s', n), ('i', ln), ('i', off))
add('rtutf8bound', ('s', 'abc'), ('i', -1), ('i', 0))
for n in ['empty', 'abc', 'e2', 'mix', 'e4', 'trunc2', 'trunc3', 'trunc4', 'bad', 'badlead', 'long']:
    for idx in [-1, 0, 1, 2, 3, 4, 5, 6, 69, 70]:
        add('rtutf8charat', ('s', n), ('i', idx))
for n in ['empty', 'abc', 'mix', 'e4', 'trunc3']:
    ln = len(S[n]) // 2
    raw = bytes.fromhex(S[n])
    def ok(o):
        return o == 0 or o == ln or (raw[o] & 0xC0) != 0x80
    for st in range(0, ln + 1):
        for en in range(st, ln + 1):
            if ok(st) and ok(en):
                add('rtutf8slice', ('s', n), ('i', st), ('i', en))


def sal_arg(a):
    return 'fh("%s")' % S[a[1]] if a[0] == 's' else str(a[1]) if a[1] >= 0 else '(0 - %d)' % -a[1]

# which functions return a string
STR = {'rtidentitystr', 'rtfmtdebug', 'rtclear', 'rtstrupper', 'rtstrlower', 'rtconcat', 'rtpush', 'rtpushchar', 'rtcharstr',
       'rtboolstr', 'rtreserve', 'rtrepeat', 'rtpadstart', 'rtpadend', 'rtreplace', 'rtutf8slice'}


def label(fn, args):
    return fn + ' ' + ' '.join(('%s' % a[1]) if a[0] == 's' else str(a[1]) for a in args)


out = ['module main;', '', '// GENERATED by tests/runtime_feat/gen_rtstr_dead.py: do not edit. Phase 8, U3 group 1: the string helpers that a Stage 3 program',
       '// cannot reach through an intrinsic, called by name (runtime.rtstr). One line per case; scratch/p8/u3/rtstr_dead_ref.c prints the',
       '// same lines from the C runtime itself, and the two outputs must be identical. Not part of run.py.', '',
       '><salivo.std.core::{outln};', '',
       'func nib(c: int) -> int {', '    if (c >= 97) { return c - 87; }', '    return c - 48;', '}', '',
       '/// The string whose bytes are given as hex text', 'func fh(h: string) -> string {', '    let n = rtstrlen(h) / 2;',
       '    let p = rtalloc(n + 1, 1);', '    let mut i = 0;', '    while (i < n) {',
       '        rtmemwritebyte(p, i, nib(rtcharat(h, i * 2)) * 16 + nib(rtcharat(h, i * 2 + 1)));', '        i = i + 1;', '    }',
       '    rtmemwritebyte(p, n, 0);', '    return rtptrtostr(p);', '}', '',
       'func hx(s: string) -> string {', '    let n = rtstrlen(s);', '    let mut r = "[" + rtintstr(n) + "]";',
       '    let digits = "0123456789abcdef";', '    let mut i = 0;', '    while (i < n) {', '        let b = rtcharat(s, i);',
       '        r = r + rtsubstr(digits, b / 16, 1) + rtsubstr(digits, b % 16, 1);', '        i = i + 1;', '    }', '    return r;', '}', '']
nfun = 0
body = []
for idx, (fn, args) in enumerate(cases):
    call = '%s(%s)' % (fn, ', '.join(sal_arg(a) for a in args))
    lab = label(fn, args).replace('"', "'")
    if fn in STR:
        body.append('    outln("%s => " + hx(%s));' % (lab, call))
    else:
        body.append('    outln("%s => " + rtintstr(%s));' % (lab, call))
# split into functions of 40 lines (the compiler has a limit on locals and statements per function)
for k in range(0, len(body), 40):
    out.append('func part%d() {' % (k // 40))
    out.extend(body[k:k + 40])
    out.append('}')
    out.append('')
    nfun += 1
# rtutf8next walks every string
nexts = ['empty', 'abc', 'e2', 'e3', 'e4', 'mix', 'trunc2', 'trunc3', 'trunc4', 'bad', 'badlead', 'long']
out.append('func walk(h: string, label: string) {')
out.append('    let s = fh(h);')
out.append('    let off = rtalloc(8, 8);')
out.append('    rtmemwritei64(off, 0, 0);')
out.append('    let n = rtstrlen(s);')
out.append('    let mut line = "rtutf8next " + label + " =>";')
out.append('    let mut guard = 0;')
out.append('    while (guard < 200) {')
out.append('        let cp = rtutf8next(s, n, off);')
out.append('        line = line + " " + rtintstr(cp) + "@" + rtintstr(rtmemreadi64(off, 0));')
out.append('        if (cp < 0) { break; }')
out.append('        guard = guard + 1;')
out.append('    }')
out.append('    outln(line);')
out.append('    rtdeallocate(off, 8, 8);')
out.append('}')
out.append('')
out.append('func main() -> int {')
for k in range(nfun):
    out.append('    part%d();' % k)
for n in nexts:
    out.append('    walk("%s", "%s");' % (S[n], n))
out.append('    outln("OK rtstr");')
out.append('    return 0;')
out.append('}')
open(os.path.join(HERE, 'rtstr_dead.sal'), 'w', encoding='utf-8', newline='\n').write('\n'.join(out) + '\n')

# the C reference
def c_arg(a):
    return 'fh("%s")' % S[a[1]] if a[0] == 's' else '%dLL' % a[1]

c = ['/* GENERATED by tests/runtime_feat/gen_rtstr_dead.py: prints the lines of rtstr_dead.sal from the C runtime itself. */',
     '#include "salivo_task_runtime.c"', '',
     'static int nib(int c) { return c >= 97 ? c - 87 : c - 48; }',
     'static char* fh(const char* h) { size_t n = strlen(h) / 2; char* p = (char*)malloc(n + 1); for (size_t i = 0; i < n; i++) p[i] = (char)(nib(h[i*2]) * 16 + nib(h[i*2+1])); p[n] = 0; return p; }',
     'static void hx(const char* s) { size_t n = strlen(s); printf("[%zu]", n); for (size_t i = 0; i < n; i++) printf("%02x", (unsigned char)s[i]); }',
     'int main(void) {', '    setvbuf(stdout, NULL, _IONBF, 0);']
for fn, args in cases:
    lab = label(fn, args)
    call = '%s(%s)' % (fn, ', '.join(c_arg(a) for a in args))
    if fn in STR:
        c.append('    printf("%s => "); hx(%s); printf("\\n");' % (lab.replace('%', '%%'), call))
    else:
        c.append('    printf("%s => %%lld\\n", (long long)%s);' % (lab.replace('%', '%%'), call))
for n in nexts:
    c.append('    { char* s = fh("%s"); long long off = 0; long long n = (long long)strlen(s); printf("rtutf8next %s =>"); for (int g = 0; g < 200; g++) { long long cp = rtutf8next(s, n, &off); printf(" %%lld@%%lld", cp, off); if (cp < 0) break; } printf("\\n"); }' % (S[n], n))
c.append('    printf("OK rtstr\\n");')
c.append('    return 0;')
c.append('}')
os.makedirs(os.path.join(ROOT, 'scratch', 'p8', 'u3'), exist_ok=True)
open(os.path.join(ROOT, 'scratch', 'p8', 'u3', 'rtstr_dead_ref.c'), 'w', encoding='utf-8', newline='\n').write('\n'.join(c) + '\n')
print(len(cases), 'cases')
