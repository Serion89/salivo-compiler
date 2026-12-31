# SPDX-License-Identifier: FSL-1.1-ALv2
"""The 100 programs of bench30, built by several compilers and timed against each other.

    python bench30.py [--runs=N] [--cap=SECONDS] [--only=16,42,...] [--native] [--gate] NAME=BUILD ... NAME=BUILD

BUILD is a Stage 3 compiler with options after commas, or a directory that holds the programs already built:

    python bench30.py --native old=C:/k/old/salivoc.exe,kiln new=C:/k/new/salivoc.exe,kiln llvm=C:/k/new/salivoc.exe,llvm
    python bench30.py new=gen4,kiln noflags=gen4,kiln,SALIVO_KILN_FLAGS=0
    python bench30.py new=/tmp/b/new old=/tmp/b/old

Every build is compared with the last one, the reference. The time is what a program measures around its own work, in
nanoseconds for one round (`ns: N, reps: R`), not the time of the process. The builds take turns, first forwards, then
backwards, so what changes in the machine falls on all of them. A program runs at least N times (default 9) and then until
its three best times lie within 2 percent of each other or --cap seconds (default 6) are over.

A row says `slower` or `faster` only when the best time and the time a quarter of the runs reach both differ by more than 3
percent, and a second series of runs, made for this row alone, says the same. `unsteady`: the two series disagree, or the best
times never came close to each other. `too short`: a build needs less than 10 microseconds for all rounds, where reading the clock is a part
of the time, or less than 100 ns for one, where the compiler worked the answer out. Such a row is not in the mean.
What the programs print must be equal. --gate: exit code 1 when a row of the first build is slower than the reference.
"""
import concurrent.futures
import math
import os
import re
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(HERE)))
SOURCES = os.path.join(os.path.dirname(HERE), 'bench30')
WORK = os.path.join(ROOT, 'target', 'bench30')
EXE = '.exe' if os.name == 'nt' else ''
THREADS = ('23', '24', '25')        # these start threads: not held on one processor
DIFFERENT, CLOSE, SHORT, WHOLE = 0.03, 0.02, 100, 10000


def native_flags():
    """what `sf --native` passes for this processor"""
    if os.name == 'nt':
        import ctypes
        has = ctypes.windll.kernel32.IsProcessorFeaturePresent
        avx2, avx512 = bool(has(40)), bool(has(41))
        bmi2 = avx2
        intel = 'GenuineIntel' in os.environ.get('PROCESSOR_IDENTIFIER', '')
    else:
        try:
            words = set(open('/proc/cpuinfo').read().split())
        except OSError:
            words = set()
        avx2, bmi2 = 'avx2' in words, 'bmi2' in words
        intel = 'GenuineIntel' in words
        avx512 = {'avx512f', 'avx512bw', 'avx512dq', 'avx512vl'} <= words
    return {'SALIVO_NATIVE': '1', 'SALIVO_CPU_AVX2': str(int(avx2)), 'SALIVO_CPU_AVX512': str(int(avx512)), 'SALIVO_CPU_BMI2': str(int(bmi2)),
            'SALIVO_CPU_INTEL': str(int(intel))}


def build(name, spec, programs, native):
    """{program: executable} of a build"""
    parts = spec.split(',')
    if os.path.isdir(parts[0]):
        return {p: os.path.join(os.path.abspath(parts[0]), p + EXE) for p in programs}
    d = os.path.join(WORK, name)
    os.makedirs(d, exist_ok=True)
    env = dict(os.environ, SALIVO_STAGE3_DIR=os.path.join(ROOT, 'compiler', 'stage3'), SALIVO_STD_DIR=os.path.join(ROOT, 'std'))
    env.update(native_flags() if native else {})
    for word in parts[1:]:
        key, eq, value = word.partition('=')
        env.update({key: value} if eq else {'SALIVO_BACKEND': word})

    def one(p):
        out = os.path.join(d, p + EXE)
        if os.path.exists(out):
            os.remove(out)
        r = subprocess.run([os.path.abspath(parts[0])], cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=600,
                           env=dict(env, SALIVO_SOURCE_FILE=os.path.join(SOURCES, p + '.sal'), SALIVO_BOOTSTRAP_OUTPUT=out))
        if r.returncode != 0 or not os.path.exists(out):
            sys.exit('%s: %s does not build: %s' % (name, p, r.stdout.decode('utf8', 'replace')[-600:]))
        return p, out
    with concurrent.futures.ThreadPoolExecutor(max(1, min(4, os.cpu_count() or 1))) as pool:
        return dict(pool.map(one, programs))


class Pin:
    """Holds this process, and with it what it starts, on one processor; KILN_BENCH_CPU names it."""

    def __init__(self):
        self.cpu = None
        if os.name == 'nt':
            import ctypes
            self.k = ctypes.windll.kernel32
            self.k.GetCurrentProcess.restype = ctypes.c_void_p
            self.k.SetProcessAffinityMask.argtypes = [ctypes.c_void_p, ctypes.c_size_t]
            self.every = (1 << min(os.cpu_count() or 1, 64)) - 1
        elif hasattr(os, 'sched_setaffinity'):
            self.every = os.sched_getaffinity(0)
        else:
            self.every = None
        if self.every is not None:
            self.cpu = int(os.environ.get('KILN_BENCH_CPU', '2' if (os.cpu_count() or 1) > 2 else '0'))

    def hold(self, on):
        if self.cpu is None:
            return
        if os.name == 'nt':
            self.k.SetProcessAffinityMask(self.k.GetCurrentProcess(), 1 << self.cpu if on else self.every)
        else:
            os.sched_setaffinity(0, {self.cpu} if on else self.every)


def once(exe):
    """(nanoseconds of one round, nanoseconds of all rounds, the output without its times)"""
    high = {'creationflags': 0x80} if os.name == 'nt' else {}       # HIGH_PRIORITY_CLASS
    r = subprocess.run([exe], cwd=WORK, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=600, **high)
    out = r.stdout.decode('utf8', 'replace').replace('\r\n', '\n')
    ns, reps, ms = re.search(r'\bns: (\d+)', out), re.search(r'\breps: (\d+)', out), re.search(r'Compute: (\d+)\.(\d\d) ms', out)
    if r.returncode != 0 or not (ns or ms):
        sys.exit('%s: exit code %d: %s' % (exe, r.returncode, out[-300:]))
    # (a build made from an older source prints hundredths of a millisecond only)
    whole = int(ns.group(1)) if ns else int(ms.group(1)) * 1000000 + int(ms.group(2)) * 10000
    text = re.sub(r'\bns: \d+', 'ns: N', re.sub(r'Compute: [\d.]+ ms', 'Compute: T ms', out)).replace(', ns: N', '')
    return whole / (int(reps.group(1)) if reps else 1), whole, text


def near(times):
    """whether the three best times lie close to each other"""
    s = sorted(times)
    return len(s) >= 3 and s[2] <= s[0] * (1 + CLOSE)


def series(exes, runs, cap):
    """[times of each build], whether one is too short to judge, the outputs seen; the builds take turns"""
    times, short, texts = [[] for _ in exes], False, set()
    start, k = time.time(), 0
    while k < runs or (not short and time.time() - start < cap and not all(near(t) for t in times)):
        if k >= 3 and time.time() - start > 3 * cap:
            break
        for q in (range(len(exes)) if k % 2 == 0 else reversed(range(len(exes)))):
            t, whole, text = once(exes[q])
            short = short or t < SHORT or whole < WHOLE
            times[q].append(t)
            texts.add(text)
        k += 1
    return times, short, texts


def quarter(times):
    return sorted(times)[len(times) // 4]


def ratios(times):
    """for each build but the last: (best time, quarter time) over the reference's"""
    best, low = max(min(times[-1]), 1e-9), max(quarter(times[-1]), 1e-9)
    return [(min(t) / best, quarter(t) / low) for t in times[:-1]]


def side(r):
    if min(r) > 1 + DIFFERENT:
        return 'slower'
    return 'faster' if max(r) < 1 / (1 + DIFFERENT) else 'equal'


def main():
    runs, cap, only, native, gate, builds = 9, 6.0, None, False, False, []
    for a in sys.argv[1:]:
        if a.startswith('--runs='):
            runs = max(3, int(a[7:]))
        elif a.startswith('--cap='):
            cap = float(a[6:])
        elif a.startswith('--only='):
            only = a[7:].split(',')
        elif a in ('--native', '--gate'):
            native, gate = native or a == '--native', gate or a == '--gate'
        elif '=' in a and not a.startswith('-'):
            builds.append(a.split('=', 1))
        else:
            sys.exit(__doc__)
    if len(builds) < 2:
        sys.exit(__doc__)
    programs = sorted((f[:-4] for f in os.listdir(SOURCES) if f.endswith('.sal')), key=lambda p: int(p.split('_')[0]))
    programs = [p for p in programs if not only or p.split('_')[0].lstrip('0') in [o.lstrip('0') for o in only] or p in only]
    os.makedirs(WORK, exist_ok=True)
    names = [n for n, _ in builds]
    exes = [build(n, spec, programs, native) for n, spec in builds]
    pin = Pin()
    print('%-26s' % 'microseconds for a round' + ''.join('%13s' % n[:12] for n in names) + ''.join('%22s' % ('%s/%s' % (n, names[-1]))[:21] for n in names[:-1]) + '  runs')
    rows, bad, slower = [], [], []
    for p in programs:
        pin.hold(p.split('_')[0] not in THREADS)
        mine = [e[p] for e in exes]
        times, short, texts = series(mine, runs, cap)
        if len(texts) != 1:
            bad.append(p)
            print('%-26s DIFFERENT OUTPUT: %s' % (p, ' | '.join(sorted(t.strip()[-120:] for t in texts))), flush=True)
            continue
        first = ratios(times)
        if short:
            words = ['too short'] * len(first)
        else:
            sides = [side(r) for r in first]
            if any(s != 'equal' for s in sides):
                again, _, _ = series(mine, runs, cap)
                sides = [s if s == t else 'unsteady' for s, t in zip(sides, [side(r) for r in ratios(again)])]
                times = [a + b for a, b in zip(times, again)]
            words = ['unsteady' if s == 'equal' and not (near(t) and near(times[-1])) else s for s, t in zip(sides, times)]
            first = ratios(times)
            rows.append([r[0] for r in first])
            if words[0] == 'slower':
                slower.append((p, first[0][0]))
        print('%-26s' % p + ''.join('%13.3f' % (min(t) / 1000) for t in times) + ''.join('%22s' % (w if w == 'too short' else '%.3f %s' % (r[0], w)) for r, w in zip(first, words)) + '%6d' % len(times[0]), flush=True)
    pin.hold(False)
    for q, n in enumerate(names[:-1]):
        if rows:
            print('%s/%s: geometric mean %.3f over %d programs, %d of them at most 1.00' % (
                n, names[-1], math.exp(sum(math.log(max(r[q], 1e-9)) for r in rows) / len(rows)), len(rows), sum(r[q] <= 1.0 for r in rows)))
    if slower:
        print('%s is slower: %s' % (names[0], ', '.join('%s %.2f' % s for s in slower)))
    print('%d of %d programs print the same in every build' % (len(programs) - len(bad), len(programs)))
    sys.exit(1 if bad or (gate and slower) else 0)


if __name__ == '__main__':
    main()
