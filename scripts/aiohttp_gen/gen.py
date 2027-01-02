#!/usr/bin/env python3
# SPDX-License-Identifier: FSL-1.1-ALv2
"""Preprocessor for the aiohttp port: expands @Struct.field offsets, @CONST values, @'c' chars, @IEQ/@MEQ/@PUT string macros
and the h_/h1_/h2_/hp_/hseg_/hc_ name prefix. Usage: gen.py  (reads *.src here, writes std/runtime/<name>.sal)."""
import re, sys, os
HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, '..', '..', 'std', 'runtime')
CSRC = os.path.join(HERE, '..', '..', 'crates', 'salivo_backend', 'src', 'salivo_aio_http.inc')

def layout(fields):
    off = 0; d = {}
    for item in fields.split():
        name, _, size = item.partition(':')
        size = int(size) if size else 8
        d[name] = off; off += size
    d['SIZE'] = off
    return d

L = {}
L['G'] = layout('stats:160 lim:160 max_conns stats_on ct_ready huff_ready ct:256 hfree:24 hfree_n:24 lock:64 hl:264 hcode:2056 hfirst:248 hcount:248 hoff:248 hsym:2056 hs:1952 fault')
L['SEG'] = layout('refs cls cap next data')
L['VIEW'] = layout('seg own p len')
L['CHUNK'] = layout('next seg p len cap data')
L['E'] = layout('type refs rt destroy conn_h proto client sid hbase hseg arena fin:256 f nf fcap pm:112 version status tform keepalive expect100 is_head_req clen tarena tn tcap tnoff tnlen tvoff tvend tf ntf head_ready in_done in_err bmode cst bleft btotal req_deadline_ns csize cext dq_h dq_t unacked recv_win data_total cur:32 out_state out_chunked out_nobody out_close pending_crlf out_len out_sent send_win oh ohn ohcap mout tout ph phn in_table queued reset reset_code local_end remote_end w aq_next tls')
L['C'] = layout('type refs rt destroy sock self proto client dead busy timed_out h1_close wbusy h2_starting h2_ready reader_closes dead_err lock:64 lim:160 rseg rpos rfill hstart p_st p_lines p_pos p_mark p_noff p_nlen p_voff p_vend p_err_status cur served h2 ww_h ww_t cq cq2 wb wb2 cqn wbcap wb2cap authority tls')
L['H2'] = layout('preface_left got_settings settings_acked goaway_sent goaway_recv ping_out fh:16 fhn flen fsid fgot pad fdata ftype fflags fex fbuf hb hbn hbcap hb_sid hb_on hb_end peer_frame peer_initwin peer_streams conn_send conn_recv conn_credit last_peer_sid next_sid goaway_last tab ntab tabcap aq_h aq_t hot naq accept_w ping_w sw_h sw_t dyn_e:2064 dyn_head dyn_n dyn_size dyn_max dout dstr dfields ping_ns ping_rtt peer_resets empty_frames ping_seq')
L['DL'] = layout('tm:48 c')   # deadline frame
L['DEC'] = layout('f nf fcap out str used cap scap listsize limit too_large')
L['PM'] = layout('METHOD:16 TARGET:16 AUTH:16 SCHEME:16 REASON:16 VERSION:16 STATUS:16 COUNT:0')

CONST = {}
def enum(names, start=0, prefix=''):
    for i, n in enumerate(names.split()):
        CONST[prefix + n] = start + i
for n, v in [('HE_BADMSG',-18),('HE_HEADER',-19),('HE_FRAMING',-20),('HE_HDRSIZE',-21),('HE_BODYSIZE',-22),('HE_VERSION',-23),
             ('HE_PROTOCOL',-24),('HE_RESET',-25),('HE_FLOW',-26),('HE_COMPRESS',-27),('HE_REFUSED',-28),('HE_GOAWAY',-29),
             ('SA_OK',0),('SA_EWOULDBLOCK',-1),('SA_EEOF',-2),('SA_ERESET',-3),('SA_ETIMEOUT',-4),('SA_ECANCELLED',-5),
             ('SA_ECLOSED',-6),('SA_EINVAL',-7),('SA_EOS',-8),('SA_ESHUTDOWN',-9),('SA_EHANDLE',-10),('SA_EFULL',-11),
             ('SA_EUNSUPPORTED',-12),('SA_ENOTASK',-13),('SA_EREFUSED',-14),('SA_EADDRINUSE',-15),('SA_ETRUNC',-16),
             ('SA_EFAILED',-17),('WK_IO',1),('OT_HTTP_CONN',7),('OT_HTTP_EX',8),('H_FIN',16),('H_SMALL',4096)]:
    CONST[n] = v
enum('DATA HEADERS PRIORITY RST SETTINGS PUSH PING GOAWAY WINDOW CONT', 0, 'F_')
CONST.update({'E_NO':0,'E_PROTOCOL':1,'E_INTERNAL':2,'E_FLOW':3,'E_CLOSED':5,'E_FRAME_SIZE':6,'E_REFUSED':7,'E_CANCEL':8,'E_COMPRESSION':9,'E_CALM':11})
enum('SEG_ALLOC POOL_HIT POOL_MISS SEG_LIVE PARSE_COPY HDR_COPY BODY_COPY SER_COPY BODY_VIEW WRITE_DIRECT CONNS EXCHANGES STREAMS RESETS REQUESTS SEG_CACHED TIMEOUTS CTL_PEAK RELOCATIONS FRAMES COUNT', 0, 'HS_')
enum('REQLINE HDRCOUNT HDRBYTES FIELD BODY CHUNK FRAME HLIST STREAMS STREAMWIN CONNWIN T_HEADER T_IDLE T_READ T_WRITE T_REQUEST T_STREAM CTLQ DRAIN RESETS COUNT', 0, 'HL_')
enum('METHOD TARGET AUTH SCHEME REASON VERSION STATUS COUNT', 0, 'PM_')
enum('NONE FIXED CHUNKED CLOSE', 0, 'BM_')
enum('SIZE0 SIZE BWS EXT SIZE_LF DATA DATA_CR DATA_LF TSTART TNAME TOWS TVAL TLF END_LF', 0, 'CS_')
enum('START START_LF METHOD TARGET VERSION RL_LF STATUS REASON HSTART HNAME HOWS HVAL HLF END_LF', 0, 'P_')

def neg(v): return '(0 - %d)' % -v if v < 0 else str(v)

BS = chr(92)
ESC = {BS + 'r': 13, BS + 'n': 10, BS + 't': 9, BS + '0': 0, BS + "'": 39, BS + BS: 92}

def lit_len(s):
    s = s.replace(BS + BS, 'x')
    s = re.sub(BS * 2 + '.', 'x', s)
    return len(s)

STR = r'"((?:[^"' + BS * 2 + r']|' + BS * 2 + r'.)*)"'

def expand(src):
    src = re.sub(r'@IEQ\(([^"]*?)' + STR + r'\)', lambda m: 'h_ieq(%s"%s", %d)' % (m.group(1), m.group(2), lit_len(m.group(2))), src)
    src = re.sub(r'@MEQ\(([^"]*?)' + STR + r'\)', lambda m: 'h_meq(%s"%s", %d)' % (m.group(1), m.group(2), lit_len(m.group(2))), src)
    src = re.sub(r'@PUT\(([^"]*?)' + STR + r'\)', lambda m: 'h_put(%s"%s", %d)' % (m.group(1), m.group(2), lit_len(m.group(2))), src)
    src = re.sub(r'(?<![A-Za-z0-9_.])((?:fnaddr_)?)(h|h1|h2|hp|hseg|hc)_', r'\1salivo_aiohttp_\2_', src)
    def off(m):
        s, f = m.group(1), m.group(2)
        return '%d /*%s.%s*/' % (L[s][f], s, f)
    src = re.sub(r'@([A-Z][A-Z0-9]*)\.([A-Za-z_][A-Za-z0-9_]*)', off, src)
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

def c_tables():
    c = open(CSRC, encoding='utf-8').read()
    m = re.search(r'g_hs\[61\]\[2\] = \{(.*?)\};', c, re.S)
    pairs = re.findall(r'\{"([^"]*)",\s*"([^"]*)"\}', m.group(1))
    assert len(pairs) == 61
    m = re.search(r'g_hl\[257\] = \{(.*?)\};', c, re.S)
    hl = [int(x) for x in m.group(1).replace('\n', ' ').split(',') if x.strip()]
    assert len(hl) == 257
    return pairs, hl

def main():
    pairs, hl = c_tables()
    for fn in sorted(os.listdir(HERE)):
        if not fn.endswith('.src'): continue
        text = open(os.path.join(HERE, fn), encoding='utf-8').read()
        text = text.replace('@@HL_HEX', ''.join('%02x' % v for v in hl))
        lines = []
        for i, (a, b) in enumerate(pairs):
            lines.append('    h_hs_set(g, %d, "%s", %d, "%s", %d);' % (i, a, len(a), b, len(b)))
        text = text.replace('@@HS_INIT', '\n'.join(lines))
        out = expand(text)
        dst = os.path.join(OUT, fn[:-4] + '.sal')
        open(dst, 'w', encoding='utf-8', newline='\n').write(out)
        print('wrote', dst, len(out.splitlines()), 'lines')
main()
