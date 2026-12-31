# SPDX-License-Identifier: FSL-1.1-ALv2
"""Text to float: a Salivo program reads numbers with rtstrfloat, and every one must have the bits that Python's float has.

    python parse_f64.py [--count=N] [--seed=N] COMPILER[,kiln|llvm|VAR=VALUE...] ...

Python rounds exactly, on every system. The kinds: 17 digits, short decimals, 12 to 21 digits with any exponent, texts exactly
between two doubles or one digit off, subnormal numbers, long rows of digits, and small and large powers of ten. Prints the
nanoseconds for one number of each kind.
"""
import os
import random
import struct
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(HERE)))
WORK = os.path.join(ROOT, 'target', 'parse_f64')
EXE = '.exe' if os.name == 'nt' else ''
WIDTH = 32
KINDS = ('digits17', 'short', 'any', 'half', 'subnormal', 'long', 'power')

PROGRAM = r'''module main;

><salivo.std.core::{outln};

// texts of 32 bytes each, zeros at their end: the bits of each on a line, then the nanoseconds for one
func main() -> int {
    let fd = rtcfileopen("numbers.bin", "rb");
    let room = 64000000;
    let buf = rtalloczeroed(room, 8);
    let mut n = 0;
    while (true) {
        let k = rtcfileread(fd, rtptrtostr(buf + n), room - n);
        if (k <= 0) { break; }
        n = n + k;
    }
    let count = n / 32;
    let to = rtalloczeroed(count * 8, 8);
    let a = rtclocknanos();
    for (let mut i = 0; i < count; i = i + 1) { rtmemwritevalfloat(to, i * 8, rtstrfloat(rtptrtostr(buf + i * 32))); }
    let each = (rtclocknanos() - a) / count;
    for (let mut i = 0; i < count; i = i + 1) { let bits = rtmemreadi64(to, i * 8); outln($"{bits}"); }
    outln($"{each}");
    return 0;
}
'''


def double(bits):
    return struct.unpack('<d', struct.pack('<Q', bits))[0]


def text(r, kind):
    if kind == 'digits17':
        return repr(r.uniform(-1000, 1000))
    if kind == 'short':
        return '%d.%0*d' % (r.randrange(100000), r.randrange(1, 7), r.randrange(10))
    if kind == 'any':
        return '%.*e' % (r.randrange(12, 22), double(r.randrange(2046 << 52 | 1) | r.randrange(2) << 63))
    if kind == 'subnormal':
        return '%.*g' % (r.randrange(1, 18), double(r.getrandbits(53)))
    if kind == 'long':
        return ''.join(r.choice('0123456789') for _ in range(r.randrange(1, 30)))
    if kind == 'power':
        return r.choice(('', '-', '+', ' ')) + '%d%s%de%d' % (r.randrange(10 ** r.randrange(1, 10)), r.choice(('.', '')), r.randrange(10 ** 9), r.randrange(-345, 320))
    v, e = 2 * (r.getrandbits(53) | 1 << 52) + 1, r.randrange(-8, 8)
    if e >= 0:
        s = str(v << e)
    else:
        s = str(v * 5 ** -e).rjust(1 - e, '0')
        s = s[:e] + '.' + s[e:]
    return (s + r.choice(('', '', '0', '1')))[:WIDTH - 1]


def build(spec, k):
    """the program, built by a compiler"""
    parts = spec.split(',')
    d = os.path.join(WORK, str(k))
    os.makedirs(d, exist_ok=True)
    src, out = os.path.join(d, 'parse.sal'), os.path.join(d, 'parse' + EXE)
    with open(src, 'w', encoding='utf8', newline='\n') as f:
        f.write(PROGRAM)
    env = dict(os.environ, SALIVO_STAGE3_DIR=os.path.join(ROOT, 'compiler', 'stage3'), SALIVO_STD_DIR=os.path.join(ROOT, 'std'),
               SALIVO_SOURCE_FILE=src, SALIVO_BOOTSTRAP_OUTPUT=out)
    for word in parts[1:]:
        key, eq, value = word.partition('=')
        env.update({key: value} if eq else {'SALIVO_BACKEND': word})
    if os.path.exists(out):
        os.remove(out)
    r = subprocess.run([os.path.abspath(parts[0])], cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=600, env=env)
    if r.returncode != 0 or not os.path.exists(out):
        sys.exit('%s: does not build: %s' % (spec, r.stdout.decode('utf8', 'replace')[-600:]))
    return out


def main():
    opts = dict(a[2:].split('=') for a in sys.argv[1:] if a.startswith('--'))
    specs = [a for a in sys.argv[1:] if not a.startswith('--')]
    count, seed, bad = int(opts.get('count', 50000)), int(opts.get('seed', 1)), 0
    os.makedirs(WORK, exist_ok=True)
    programs = [build(s, k) for k, s in enumerate(specs)]
    for kind in KINDS:
        r = random.Random('%d %s' % (seed, kind))
        texts = [text(r, kind) for _ in range(count)]
        with open(os.path.join(WORK, 'numbers.bin'), 'wb') as f:
            f.write(b''.join(t.encode().ljust(WIDTH, b'\0') for t in texts))
        want = [struct.unpack('<q', struct.pack('<d', float(t)))[0] for t in texts]
        row = []
        for spec, p in zip(specs, programs):
            got = subprocess.run([p], cwd=WORK, stdout=subprocess.PIPE, timeout=600).stdout.decode().split()
            wrong = [(t, w, g) for t, w, g in zip(texts, want, got) if int(g) != w] if len(got) == count + 1 else [('', 0, 'the program did not finish')]
            if wrong:
                bad += 1
                print('%s, %s: %d wrong, first %r: %x, want %x' % (kind, spec, len(wrong), wrong[0][0], int(wrong[0][2]) % 2 ** 64, wrong[0][1] % 2 ** 64)
                      if wrong[0][0] else '%s, %s: %s' % (kind, spec, wrong[0][2]))
            row.append('%s ns' % got[-1] if got else '-')
        print('%-10s %d numbers  %s' % (kind, count, '  '.join(row)))
    print('parse_f64: %s' % ('%d kinds wrong' % bad if bad else 'PASS'))
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
