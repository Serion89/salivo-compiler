# SPDX-License-Identifier: FSL-1.1-ALv2
"""The lifter refuses LLVM text that uses a value no instruction defines.

    python compiler/custom_backend_test/tools/ll_undef.py FILE.ll|DIRECTORY ... [--exe=PATH]

Takes one operand of every kind (instruction with its types, and place in it) that occurs in the files, renames it to a
value that does not exist, and expects `custom_backend_test ll-obj` to name that line and to write no object.
"""
import glob
import os
import re
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(HERE)))
EXE = os.path.join(ROOT, 'build', 'custom_backend_test' + ('.exe' if os.name == 'nt' else ''))


def operands(path, lines, seen):
    """adds {kind: (path, line, from, to)} for the operands of kinds not seen yet"""
    types = set(re.findall(r'^(%[\w.]+) = type', '\n'.join(lines), re.M))
    inside = False
    for i, l in enumerate(lines):
        if l.startswith('define') or l.startswith('}'):
            inside = l.startswith('define')
            continue
        if not inside or l.strip().startswith(';'):
            continue
        at = l.index('=') + 1 if re.match(r'\s*%[\w.]+\s*=', l) else 0
        shape = re.sub(r'\d+', 'N', re.sub(r'%[\w.]+', '%', re.sub(r'@(?!llvm)[\w.$]+', '@', l[at:])))[:90]
        for k, m in enumerate(re.finditer(r'%[\w.]+', l[at:])):
            before = l[at:at + m.start()].rstrip()
            # labels and types are no values; the second word of a phi's pair is a label
            if before.endswith('label') or m.group(0) in types or (' phi ' in l and before.endswith(',')):
                continue
            seen.setdefault((shape, k), (path, i, at + m.start(), at + m.end()))


def main():
    global EXE
    files = []
    for a in sys.argv[1:]:
        if a.startswith('--exe='):
            EXE = os.path.abspath(a[6:])
        else:
            files += sorted(glob.glob(os.path.join(a, '*.ll'))) if os.path.isdir(a) else [a]
    text, seen = {f: open(f, encoding='utf8', errors='replace').read().split('\n') for f in files}, {}
    for f in files:
        operands(f, text[f], seen)
    with tempfile.TemporaryDirectory() as d:
        def one(job):
            n, (path, i, a, b) = job
            lines = list(text[path])
            lines[i] = lines[i][:a] + '%no.such.value' + lines[i][b:]
            src, obj = os.path.join(d, '%d.ll' % n), os.path.join(d, '%d.o' % n)
            with open(src, 'w', encoding='utf8') as f:
                f.write('\n'.join(lines))
            r = subprocess.run([EXE, 'll-obj', src, obj], capture_output=True, text=True, errors='replace')
            os.remove(src)
            ok = not os.path.exists(obj) and 'line %d:' % (i + 1) in r.stdout + r.stderr
            return None if ok else '%s:%d: %s\n    %s' % (path, i + 1, lines[i].strip(), (r.stdout + r.stderr).strip()[:200] or 'accepted')
        with ThreadPoolExecutor(os.cpu_count() or 2) as ex:
            bad = [r for r in ex.map(one, enumerate(seen.values())) if r]
    for b in bad:
        print(b)
    print('ll_undef: %d kinds of operands in %d files, %d not refused in their line' % (len(seen), len(files), len(bad)))
    sys.exit(1 if bad or not seen else 0)


if __name__ == '__main__':
    main()
