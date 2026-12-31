# SPDX-License-Identifier: FSL-1.1-ALv2
"""What the machine-code checker behind --certify accepts and refuses: python cert_tests.py [--no-build]

cert_tests/*.ll are compiled for System V and Win64. The checker has to accept the object and to bound the instructions of
main; where the object runs on this machine, clang links it and it has to end with the exit code that its first line names.
Then bytes of the object are changed: CHANGES lists what has to be refused then."""
import glob
import os
import re
import shutil
import subprocess
import sys
import tempfile

import sandbox

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(HERE)))
EXE = os.path.join(ROOT, 'build', 'custom_backend_test' + ('.exe' if os.name == 'nt' else ''))

# name of the program: (what is changed, its bytes, the bytes instead). cpuid and xgetbv are accepted, on purpose: they touch
# no memory and need no privilege. Their neighbors are not.
CHANGES = {'fma_cpuid': [('xgetbv to xsetbv', '0f01d0', '0f01d1'), ('xgetbv to monitor', '0f01d0', '0f01c8'),
                         ('cpuid to rsm', '0fa2', '0faa'), ('cpuid to push fs', '0fa2', '0fa0')],
           'bextr': [('bextr to its memory form', 'c4e2??f7??', '........05'), ('bextr to 32 bits', 'c4e2??f7??', '....W0....'),
                     ('bextr to L = 1', 'c4e2??f7??', '....L1....'), ('bextr to shlx', 'c4e2??f7??', '....P1....'),
                     ('bextr to another opcode', 'c4e2??f7??', '......f4..')]}

# what a program is compiled with, and the flag of /proc/cpuinfo that it needs to run
ENV = {'bextr': {'SALIVO_KILN_BEXTR': '1'}}
NEEDS = {'bextr': 'bmi1'}

# the cpuid instructions of main, which the bound leaves out and names
CPUID = {'fma_cpuid': 2, 'cpuid_count': 4}


def change(data, old, new):
    """data with the first place that matches old changed, or None. In old ?? is any byte; in new .. keeps a byte and W0, L1
    and P1 change one field of a VEX prefix"""
    m = re.search(b''.join(b'.' if old[k:k + 2] == '??' else re.escape(bytes.fromhex(old[k:k + 2])) for k in range(0, len(old), 2)), data, re.S)
    if not m:
        return None
    b = bytearray(m.group())
    for k in range(len(b)):
        c = new[2 * k:2 * k + 2]
        b[k] = {'..': b[k], 'W0': b[k] & 127, 'L1': b[k] | 4, 'P1': b[k] | 1}[c] if c in ('..', 'W0', 'L1', 'P1') else int(c, 16)
    return data[:m.start()] + bytes(b) + data[m.end():]


def can_run(name):
    try:
        return name not in NEEDS or NEEDS[name] in open('/proc/cpuinfo').read().split()
    except OSError:
        return False


def run(cmd, env=None):
    r = subprocess.run(cmd, env=dict(os.environ, **(env or {})), stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    return r.returncode, r.stdout.decode('utf8', 'replace').replace('\r\n', '\n')


def check(path, elf, d):
    """the failures of one program for one ABI, and how many checks were made"""
    name = os.path.basename(path)[:-3]
    obj = os.path.join(d, name + ('.elf.o' if elf else '.win.obj'))
    abi = ['--elf'] if elf else []
    code, out = run([EXE, 'cert', path, obj, *abi], ENV.get(name))
    if code != 0 or 'CHECK-OK' not in out:
        return ['not accepted: ' + out[-300:]], 1
    bad, checks = [], 3
    if not re.search(r'^INSNS main \d+', out, re.M):
        bad.append('no bound for main: ' + ''.join(re.findall('INSNS.*', out)))
    n = sum(int(x) for x in re.findall(r'^INSNS main \d+ ccalls \d+ cpuid (\d+)$', out, re.M))
    if n != CPUID.get(name, 0):
        bad.append('%d cpuid, expected %d: ' % (n, CPUID.get(name, 0)) + ''.join(re.findall('INSNS.*', out)))
    if elf == (os.name != 'nt') and shutil.which('clang') and can_run(name):
        checks += 1
        exe = obj + '.exe'
        want = int(re.search(r'exit code (\d+)', open(path).readline()).group(1))
        code, out = run(['clang', '-w', obj, '-o', exe])
        got = run([exe])[0] if code == 0 else out
        if got != want:
            bad.append('exit code %s, expected %d' % (got, want))
    data = open(obj, 'rb').read()
    for what, old, new in CHANGES.get(name, []):
        checks += 1
        changed = change(data, old, new)
        if changed is None:
            bad.append('%s: these bytes are not in the object' % what)
            continue
        with open(obj, 'wb') as f:
            f.write(changed)
        code, out = run([EXE, 'check-obj', path, obj, *abi])
        if code == 0 or 'unknown instruction' not in out:
            bad.append('%s: not refused: %s' % (what, out[-200:]))
    return bad, checks


def main():
    if '--no-build' not in sys.argv:
        sandbox.build()
    failed = total = 0
    with tempfile.TemporaryDirectory() as d:
        for path in sorted(glob.glob(os.path.join(HERE, 'cert_tests', '*.ll'))):
            for elf in (True, False):
                bad, n = check(path, elf, d)
                total += n
                failed += len(bad)
                for b in bad:
                    print('FAIL %s %s: %s' % (os.path.basename(path), 'System V' if elf else 'Win64', b))
    print('cert tests: %d checks, %d failed' % (total, failed))
    sys.exit(int(failed > 0))


if __name__ == '__main__':
    main()
