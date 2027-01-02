#!/usr/bin/env python3
# SPDX-License-Identifier: FSL-1.1-ALv2
"""Preprocessor for the db port (salivo_db_runtime.c -> std/runtime/db*.sal). Reads *.src here, writes std/runtime/<name>.sal.
Expands, in this order:
  $r(x, S.f)  -> rtmemreadi64(x, <offset of S.f>)        $w(x, S.f, v) -> rtmemwritei64(x, <offset>, v)       $p(x, S.f) -> (x + <offset>)
  @S.f -> the offset of field f of layout S (comment names it)        @NAME -> a numeric constant         @'c' -> a character code
  d_name -> salivo_dbx_name (private helper)   e_name -> salivo_db_x_name (extern)   o_name -> salivo_dbos_name (OS file helper)
Layouts: every field is one 8-byte word unless `name:size` gives a size in bytes. Usage: python scripts/db_gen/gen.py"""
import re, os, sys
HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, '..', '..', 'std', 'runtime')

def layout(fields):
    off = 0; d = {}
    for item in fields.split():
        name, _, size = item.partition(':')
        size = int(size) if size else 8
        d[name] = off; off += size
    d['SIZE'] = off
    return d

L = {}
L['BUF'] = layout('p n cap')
L['URL'] = layout('driver port host:256 user:128 pass:128 db:128 path:512 tls')
L['CONN'] = layout('driver sock lite broken in_txn std_strings no_backslash last_used created err:512 seq url:%d pg_pid pg_secret my_thread connect_ms deadline grace tok tok_gen in_query stop kill scr:32 cell:16 psc:64 my_eof stmts stmt_tick tls' % layout('driver port host:256 user:128 pass:128 db:128 path:512 tls')['SIZE'])
L['MG'] = layout('used busy req')   # offsets relative to the end of the CONN block: see MGBASE
L['LS'] = layout('sql len st tick')   # one remembered SQLite statement; CONN.stmts points at LITE_STMTS of them
L['RES'] = layout('cols rows cap_rows names cells affected last_id s owner')
L['STR'] = layout('lease done failed tok_gen tok st row in:24 buf cap shown_buf shown_cap')
L['POOL'] = layout('used closing busy url:%d max open in_use timeout_ms idle_check_ms connect_ms query_ms idle_ms life_ms idle:2048 nidle mu:64 cv:64 stat_created stat_waits stat_timeouts stat_broken stat_rollbacks stat_checkouts stat_expired err:512 wait_head wait_tail' % L['URL']['SIZE'])
L['LEASE'] = layout('c pool used busy stream owner')
L['WT'] = layout('task parker fired value status prev next pad timer:48 tw:64 deadline entered p linked owner')
L['TOK'] = layout('cancelled gen used next')
L['CALL'] = layout('a b c s1 s2 r')
L['G'] = layout('lock:64 pools leases results tokens free_lease high_lease free_res free_res_n high_res free_tok high_tok tok_gen last_err:512 reaper mg mg_open_err:512')
L['SC'] = layout('bufs:128 failed raw:24 server_first:1024 r:512 s64:256 ibuf:32 salted:32 ckey:32 skey:32 stored:32 sig:32 proof:32 ssig:32 vexp:128')
L['JS'] = layout('s i n depth err tmp:32')
L['MS'] = layout('bufs:128 raw:24 conv:32 pay:1024 okv:16 em:400 done:16 server_first:1024 rn:512 s64:256 ibuf:32 salted:32 ckey:32 skey:32 stored:32 sig:32 proof:32 ssig:32 vexp:128')
for k in ('MG',):
    pass
CONN_SIZE = L['CONN']['SIZE']
L['MG'] = {'used': CONN_SIZE, 'busy': CONN_SIZE + 8, 'req': CONN_SIZE + 16, 'SIZE': CONN_SIZE + 24}

CONST = {
    'DRV_SQLITE': 1, 'DRV_PG': 2, 'DRV_MYSQL': 3,
    'CHUNK': 256, 'LITE_STMTS': 16, 'LITE_SQL_MAX': 4096, 'MAX_POOLS': 64, 'MAX_CONNS_PER_POOL': 256, 'MAX_RESULTS': 4096, 'MAX_TOKENS': 4096, 'MAX_LEASES': 16384, 'MG_MAX': 64,
    'DB_MAX_MESSAGE': 268435456, 'BN_SIZE': 2088, 'M32': 4294967295,
}

def neg(v): return '(0 - %d)' % -v if v < 0 else str(v)

def split_args(s):
    args = []; depth = 0; cur = ''; instr = False; i = 0
    while i < len(s):
        ch = s[i]
        if instr:
            cur += ch
            if ch == '\\': cur += s[i + 1]; i += 1
            elif ch == '"': instr = False
        elif ch == '"': instr = True; cur += ch
        elif ch in '([': depth += 1; cur += ch
        elif ch in ')]': depth -= 1; cur += ch
        elif ch == ',' and depth == 0: args.append(cur.strip()); cur = ''
        else: cur += ch
        i += 1
    args.append(cur.strip())
    return args

def find_close(s, i):
    depth = 0; instr = False
    while i < len(s):
        ch = s[i]
        if instr:
            if ch == '\\': i += 1
            elif ch == '"': instr = False
        elif ch == '"': instr = True
        elif ch == '(': depth += 1
        elif ch == ')':
            depth -= 1
            if depth == 0: return i
        i += 1
    raise SystemExit('unbalanced $ macro')

def off(field):
    s, f = field.split('.')
    if s not in L or f not in L[s]: raise SystemExit('unknown field ' + field)
    return L[s][f]

def macros(src):
    out = ''; i = 0
    while i < len(src):
        m = re.compile(r'\$([rwp])\(').match(src, i)
        if m:
            close = find_close(src, m.end() - 1)
            args = split_args(macros(src[m.end():close]))
            k = m.group(1)
            if k == 'r': out += 'rtmemreadi64(%s, %d)' % (args[0], off(args[1]))
            elif k == 'w': out += 'rtmemwritei64(%s, %d, %s)' % (args[0], off(args[1]), args[2])
            else: out += '(%s + %d)' % (args[0], off(args[1]))
            i = close + 1
        else:
            out += src[i]; i += 1
    return out

BS = chr(92)
ESC = {BS + 'n': 10, BS + 'r': 13, BS + 't': 9, BS + '0': 0, BS + "'": 39, BS + BS: 92}

def expand(src):
    src = macros(src)
    src = re.sub(r'(?<![A-Za-z0-9_.@])((?:fnaddr_)?)d_(?=[a-z])', r'\1salivo_dbx_', src)
    src = re.sub(r'(?<![A-Za-z0-9_.@])((?:fnaddr_)?)e_(?=[a-z])', r'\1salivo_db_x_', src)
    src = re.sub(r'(?<![A-Za-z0-9_.@])((?:fnaddr_)?)o_(?=[a-z])', r'\1salivo_dbos_', src)
    def field(m):
        s, f = m.group(1), m.group(2)
        return '%d /*%s.%s*/' % (L[s][f], s, f)
    src = re.sub(r'@([A-Z][A-Z0-9]*)\.([A-Za-z_][A-Za-z0-9_]*)', field, src)
    def const(m):
        n = m.group(1)
        if n not in CONST: raise SystemExit('unknown constant @' + n)
        return '%s /*%s*/' % (neg(CONST[n]), n)
    src = re.sub(r'@([A-Z][A-Z0-9_]*)\b(?!\.)', const, src)
    def ch(m):
        t = m.group(1)
        v = ESC[t] if t in ESC else ord(t)
        return "%d /*'%s'*/" % (v, t)
    src = re.sub(r"@'(" + BS * 2 + r".|[^" + BS * 2 + r"'])'", ch, src)
    return src

def md5k():
    c = open(os.path.join(HERE, '..', '..', 'crates', 'salivo_backend', 'src', 'salivo_db_runtime.c'), encoding='utf-8').read()
    m = re.search(r'static const uint32_t K\[64\] = \{(.*?)\};', c, re.S)
    vals = [x.strip() for x in m.group(1).replace('\n', ' ').split(',') if x.strip()]
    assert len(vals) == 64
    return ''.join('%08x' % int(v, 16) for v in vals)

def main():
    for fn in sorted(os.listdir(HERE)):
        if not fn.endswith('.src'): continue
        text = open(os.path.join(HERE, fn), encoding='utf-8').read()
        text = text.replace('@@MD5_K', md5k())
        out = expand(text)
        dst = os.path.join(OUT, fn[:-4] + '.sal')
        open(dst, 'w', encoding='utf-8', newline='\n').write(out)
        print('wrote', dst, len(out.splitlines()), 'lines')
main()
