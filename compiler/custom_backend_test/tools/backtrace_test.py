# SPDX-License-Identifier: FSL-1.1-ALv2
"""The stack that a panic prints with SALIVO_BACKTRACE=1, and the one that gdb shows, on Linux:

    python backtrace_test.py COMPILER[,kiln|llvm] ...

Two programs panic in four ways: behind frames of every size and with many saved registers, from an index out of range, from
a failed assertion, and on a task's own stack. The names have to be the ones in the program, in order, from the panic to main
or to the task's function. Every program is built plain and stripped (the same number of frames, without names). For the
first program gdb, where it is installed, has to show the same frames, and cfi_check.py compares Kiln's unwind tables with
the stack at every instruction. With kiln also with SALIVO_KILN_NOFP=0, functions with a frame pointer."""
import os
import re
import shutil
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(HERE)))
WORK = os.path.join(ROOT, 'target', 'backtrace')

HEAD = '''module main;
><salivo.std.core::{outln, panic, assert};
><salivo.std.collections::{Vec, vecNew, push, get};
'''
# (functions that call themselves are never inlined; the call behind a condition that never holds makes them such)
FRAMES = HEAD + '''
func leaf(v: Vec<int>, i: int, how: int) -> int {
    if (i > 1000000) { return leaf(v, i - 7, how) + leaf(v, i - 9, how); }
    if (how == 0) { panic("boom"); }
    if (how == 1) { return get<int>(v, 100 + i); }
    assert(i == -5, "no");
    return i;
}
func small(v: Vec<int>, i: int, how: int) -> int {
    if (i > 1000000) { return small(v, i - 7, how); }
    return leaf(v, i, how) + 1;
}
func middle(v: Vec<int>, a: int, b: int, c: int, d: int, how: int) -> int {
    if (a > 1000000) { return middle(v, a - 1, b, c, d, how); }
    let mut s = 0;
    for (let mut i = 0; i < 3; i = i + 1) { s = s + a * i + b - c + d; }
    let r = small(v, s %% 3, how);
    return r + a + b * c + d + s;
}
func wide(v: Vec<int>, n: int, x: float, how: int) -> int {
    if (n > 1000000) { return wide(v, n - 1, x, how); }
%s    let r = middle(v, n, 2, 3, 4, how);
    return r%s;
}
func deep(v: Vec<int>, n: int, how: int) -> int {
    if (n == 0) { return wide(v, 1, 0.5, how) + 1; }
    return deep(v, n - 1, how) * 3 + n;
}
func main() -> int {
    let mut v = vecNew<int>();
    v = push<int>(v, 3);
    let how = len(env("HOW", ""));
    outln("start");
    return deep(v, 3, how) %% 7;
}
''' % (''.join('    let k%d = get<int>(v, 0) * (n + %d) ^ (n << %d);\n' % (i, 3 * i + 1, i % 9) for i in range(40)), ''.join(' + k%d' % i for i in range(40)))
TASK = '''module main;
><salivo.std.core::{outln, panic};
><salivo.std.runtime::{runtimeCreate, runtimeRun, sleep};
func inner(n: int) -> int {
    if (n > 1000000) { return inner(n - 3); }
    let s = sleep(1);
    if (n == 7) { panic("in a task"); }
    return n;
}
func outer(n: int) -> int {
    if (n > 1000000) { return outer(n - 3) + 1; }
    return inner(n + 2) * n;
}
func root(arg: int) -> int { return outer(arg) + 1; }
func main() -> int {
    let rt = runtimeCreate(2).value;
    let r = runtimeRun(rt, root, 5);
    outln("not reached");
    return 0;
}
'''
CHAIN = ['leaf', 'small', 'middle', 'wide', 'deep', 'deep', 'deep', 'deep', 'main']
RUNS = [('frames', FRAMES, '', ['panic'] + CHAIN), ('frames', FRAMES, 'x', ['salivo_vec_oob'] + CHAIN), ('frames', FRAMES, 'xx', CHAIN),
        ('task', TASK, '', ['panic', 'inner', 'outer', 'root'])]


def build(cc, kind, src, out, extra):
    open(out + '.sal', 'w').write(src)
    env = dict(os.environ, SALIVO_BACKEND=kind, SALIVO_SOURCE_FILE=out + '.sal', SALIVO_BOOTSTRAP_OUTPUT=out,
               SALIVO_STAGE3_DIR=os.path.join(ROOT, 'compiler', 'stage3'), SALIVO_STD_DIR=os.path.join(ROOT, 'std'), SALIVO_TARGET_OS='linux',
               SALIVO_TARGET_TRIPLE='x86_64-unknown-linux-gnu', **extra)
    r = subprocess.run([cc], env=env, capture_output=True, text=True)
    if r.returncode or not os.path.exists(out):
        sys.exit('%s does not build:\n%s' % (out, (r.stdout + r.stderr)[-2000:]))


def main():
    os.makedirs(WORK, exist_ok=True)
    bad = checks = 0
    gdb = shutil.which('gdb')
    for arg in sys.argv[1:]:
        cc, kind = (arg.split(',') + ['kiln'])[:2]
        modes = [('', {})] + ([('nofp0', {'SALIVO_KILN_NOFP': '0'})] if kind == 'kiln' else [])
        for tag, extra in modes:
            built = {}
            for name, src, how, want in RUNS:
                if kind == 'llvm':       # (LLVM inlines the others)
                    want = [w for w in want if w in ('salivo_vec_oob', 'deep', 'main', 'root')]
                if name not in built:
                    exe = os.path.join(WORK, '-'.join(x for x in (name, kind, tag) if x))
                    build(os.path.abspath(cc), kind, src, exe, extra)
                    build(os.path.abspath(cc), kind, src, exe + '-stripped', dict(extra, SALIVO_STRIP='1'))
                    built[name] = exe
                exe, env = built[name], dict(os.environ, SALIVO_BACKTRACE='1', HOW=how)
                rows = []
                for e in (exe, exe + '-stripped'):
                    r = subprocess.run([e], env=env, capture_output=True, text=True, timeout=60)
                    rows.append(re.findall(r'^ +\d+: (\S+)', r.stderr, re.M))
                got = [re.sub(r'\+0x.*', '', x) for x in rows[0]]
                errs = []
                if got[:len(want)] != want:
                    errs.append('the panic prints %s' % ' '.join(got))
                if len(rows[1]) != len(rows[0]):
                    errs.append('stripped: %d frames, not %d' % (len(rows[1]), len(rows[0])))
                if gdb and name == 'frames':
                    r = subprocess.run([gdb, '-batch', '-nx', '-ex', 'break salivo_panic_trace', '-ex', 'run', '-ex', 'bt', exe], env=env, capture_output=True, text=True, timeout=120)
                    seen = re.findall(r'^#\d+ +(?:0x[0-9a-f]+ in )?(\S+) \(', r.stdout, re.M)
                    if seen != ['salivo_panic_trace'] + want:
                        errs.append('gdb shows %s' % ' '.join(seen))
                if kind == 'kiln' and name == 'frames':
                    r = subprocess.run([sys.executable, os.path.join(HERE, 'cfi_check.py'), exe, '--quiet', '--steps=100000'], env=env, capture_output=True, text=True)
                    if r.returncode:
                        errs.append('unwind tables: ' + r.stdout.replace('\n', ' ')[:400])
                checks += 1
                bad += bool(errs)
                print('%s %s %s %s: %s' % ('FAIL' if errs else 'ok  ', kind, tag or '-', name + ':' + str(len(how)), '; '.join(errs) or '%d frames' % len(got)))
    print('backtrace: %s, %d of %d' % ('FAIL' if bad else 'PASS', checks - bad, checks))
    sys.exit(1 if bad else 0)


if __name__ == '__main__':
    main()
