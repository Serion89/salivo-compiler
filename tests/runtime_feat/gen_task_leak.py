"""Phase 8, U3: generates tests/runtime_feat/task_leak.sal, the leak gate of the task core: a 100000-call loop of every allocating
call (error paths included) must leave the process heap flat, with the C runtime and with the Salivo runtime. Each case runs
once to warm up, then again while measured (pattern of crypto_leak.sal). Usage: python tests/runtime_feat/gen_task_leak.py"""
import os

HERE = os.path.dirname(os.path.abspath(__file__))
N = 100000
# (tag, setup lines run once before the case, body statement run N times, iterations)
cases = [
    ('upper', '', 'lkSink = lkSink + len(rtupper("Hello, World cafe and more text"));'),
    ('lower', '', 'lkSink = lkSink + len(rtlower("Hello, World CAFE and more text"));'),
    ('trim', '', 'lkSink = lkSink + len(rttrim("   padded   "));'),
    ('trim empty', '', 'lkSink = lkSink + len(rttrim("    "));'),
    ('substr', '', 'lkSink = lkSink + len(rtsubstr("Hello, World", 3, 5));'),
    ('substr out of range', '', 'lkSink = lkSink + len(rtsubstr("Hello, World", 30, 5));'),
    ('debugstr', '', 'lkSink = lkSink + len(rtdebugstr("a\\"b\\\\c\\nd"));'),
    ('intstr', '', 'lkSink = lkSink + len(rtintstr(lkSink + 123456789));'),
    ('strint', '', 'lkSink = lkSink + rtstrint("-123456");'),
    ('cpstr', '', 'lkSink = lkSink + len(rtcpstr(8364));'),
    ('cpstr invalid', '', 'lkSink = lkSink + len(rtcpstr(0 - 5));'),
    ('debugchar', '', 'lkSink = lkSink + len(rtdebugchar(233));'),
    ('bufstr', 'let bp = rtalloc(32, 1); rtmemwritebyte(bp, 0, 65); rtmemwritebyte(bp, 1, 66);', 'lkSink = lkSink + len(rtbufstr(bp, 2));'),
    ('bufstr bad', '', 'lkSink = lkSink + len(rtbufstr(0, 2));'),
    ('getenv', '', 'lkSink = lkSink + len(rtgetenv("PATH"));'),
    ('getenv missing', '', 'lkSink = lkSink + len(rtgetenv("SALIVO_NO_SUCH_VARIABLE_U3"));'),
    ('alloc small', '', 'let p = rtalloc(40, 8); lkSink = lkSink + (p & 1); rtdeallocate(p, 40, 8);'),
    ('alloc large', '', 'let p = rtalloc(70000, 8); lkSink = lkSink + (p & 1); rtdeallocate(p, 70000, 8);'),
    ('alloc zeroed', '', 'let p = rtalloczeroed(300, 8); lkSink = lkSink + rtmemreadbyte(p, 9); rtdeallocate(p, 300, 8);'),
    ('alloc aligned', '', 'let p = rtalloc(100, 64); lkSink = lkSink + (p & 1); rtdeallocate(p, 100, 64);'),
    ('alloc failure', '', 'lkSink = lkSink + rtalloc(4611686018427387904, 8);'),
    ('realloc', '', 'let p = rtalloc(24, 8); let q = rtreallocate(p, 24, 700, 8); let r = rtreallocate(q, 700, 50, 8); rtdeallocate(r, 50, 8);'),
    ('realloc to zero', '', 'let p = rtalloc(24, 8); lkSink = lkSink + rtreallocate(p, 24, 0, 8);'),
    ('realloc failure', '', 'let p = rtalloc(24, 8); lkSink = lkSink + rtreallocate(p, 24, 4611686018427387904, 8); rtdeallocate(p, 24, 8);'),
    ('arc', '', 'let c = rtalloc(16, 8); rtarcinit(c); rtarcretain(c); rtarcdowngrade(c); rtarcrelease(c); rtarcrelease(c); rtarcweakrelease(c);'),
    ('arc upgrade', '', 'let c = rtalloc(16, 8); rtarcinit(c); rtarcdowngrade(c); rtarcrelease(c); lkSink = lkSink + rtarcupgrade(c); rtarcweakrelease(c);'),
    ('channel str', 'let ch = rtchannelcreate();', 'rtchannelsend(ch, "a message of some length"); lkSink = lkSink + len(rtchannelrecv(ch));'),
    ('channel int as str', 'let ch = rtchannelcreate();', 'rtchannelsendi64(ch, 123456789012); lkSink = lkSink + len(rtchannelrecv(ch));'),
    ('channel i64', 'let ch = rtchannelcreate();', 'rtchannelsendi64(ch, 5); lkSink = lkSink + rtchannelrecvi64(ch);'),
    ('channel str as i64', 'let ch = rtchannelcreate();', 'rtchannelsend(ch, "77"); lkSink = lkSink + rtchannelrecvi64(ch);'),
    ('channel create close', '', 'let ch = rtchannelcreate(); rtchannelsend(ch, "pending one"); rtchannelsend(ch, "pending two"); rtchannelclose(ch);'),
    ('channel bad handle', '', 'lkSink = lkSink + rtchannelsend(300, "x") + rtchannelsendi64(0, 1) + len(rtchannelrecv(0)) + rtchannelrecvi64(300) + rtchannelclose(0);'),
    ('channel closed', 'let ch = rtchannelcreate(); rtchannelclose(ch);', 'lkSink = lkSink + rtchannelsend(ch, "x") + len(rtchannelrecv(ch)) + rtchannelrecvi64(ch);'),
    ('task', '', 'let t = rttaskspawnfn(leakWork, 4); lkSink = lkSink + rttaskexecute(t); rttaskdestroy(t); rttaskdequeueready();'),
    ('task val', '', 'let t = rttaskspawnval(9); lkSink = lkSink + rttaskexecute(t); rttaskdestroy(t); rttaskdequeueready();'),
    ('task fail', '', 'let t = rttaskspawnval(9); rttaskfail(t, "boom"); lkSink = lkSink + rttaskexecute(t); rttaskdestroy(t); rttaskdequeueready();'),
    ('task cancel', '', 'let t = rttaskspawnval(9); rttaskcancel(t); lkSink = lkSink + rttaskexecute(t); rttaskdequeueready();'),
    ('task bad', '', 'lkSink = lkSink + rttaskexecute(0) + rttaskgetstate(70000) + rttaskcancel(0) + rttaskfail(0, "x");'),
    ('scope', 'let sc = rtscopecreate();', 'let t = rttaskspawnval(2); lkSink = lkSink + rttaskexecute(t); rttaskdestroy(t); rttaskdequeueready(); lkSink = lkSink + rtscopewaitany(sc);'),
    ('timer', '', 'let t = rttimercreate(100000); lkSink = lkSink + rttimerisactive(t); rttimercancel(t);'),
    ('timer stale', '', 'let t = rttimercreate(100000); rttimercancel(t); lkSink = lkSink + rttimercancel(t) + rttimerisactive(t);'),
    ('random', '', 'lkSink = lkSink + (rtrandomint() & 1);'),
    ('time', '', 'lkSink = lkSink + (rttimenowms() & 1);'),
    ('file open close', '', 'let f = rtcfileopen("build/leak_u3.bin", "wb"); lkSink = lkSink + rtcfilewrite(f, "abc", 3); lkSink = lkSink + rtcfileclose(f);'),
    ('file open missing', '', 'lkSink = lkSink + rtcfileopen("build/leak_u3_missing/none.bin", "rb");'),
    ('file read string', 'let wf = rtcfileopen("build/leak_u3_r.bin", "wb"); rtcfilewrite(wf, "0123456789abcdef0123456789abcdef", 32); rtcfileclose(wf);', 'let f = rtcfileopen("build/leak_u3_r.bin", "rb"); lkSink = lkSink + len(rtcfilereadstring(f)); rtcfileclose(f);'),
    ('file read string bad', '', 'lkSink = lkSink + len(rtcfilereadstring(0 - 3));'),
    ('file copy', '', 'lkSink = lkSink + rtcfilecopy("build/leak_u3_r.bin", "build/leak_u3_c.bin");'),
    ('file copy missing', '', 'lkSink = lkSink + rtcfilecopy("build/leak_u3_none.bin", "build/leak_u3_c.bin");'),
    ('file exists remove', '', 'lkSink = lkSink + rtcfileexists("build/leak_u3_c.bin") + rtcfileremove("build/leak_u3_c.bin");'),
    ('file meta', 'let mf = rtcfileopen("build/leak_u3_r.bin", "rb");', 'lkSink = lkSink + rtcfilemetadatasize(mf) + rtcfilemetadatatype(mf) + rtcfilemetadatamtime(mf);'),
    ('dir list string', '', 'lkSink = lkSink + len(rtcdirliststring("tests/runtime_feat"));'),
    ('dir list string missing', '', 'lkSink = lkSink + len(rtcdirliststring("build/leak_u3_nodir"));'),
    ('dir list', '', 'lkSink = lkSink + rtcdirlist("tests/runtime_feat");'),
    ('dir create remove', '', 'lkSink = lkSink + rtcdircreate("build/leak_u3_dir") + rtcdirexists("build/leak_u3_dir") + rtcdirremove("build/leak_u3_dir");'),
    ('cwd', '', 'lkSink = lkSink + len(rtprocesscwd());'),
]

out = ['module main;', '',
       '// GENERATED by tests/runtime_feat/gen_task_leak.py: do not edit. Phase 8, U3 leak gate: %d-call loops of every allocating call of the' % N,
       '// task core (strings, allocator, ARC, channels, tasks, scopes, timers, files, directories), error paths included, must leave',
       '// the process heap flat (under 64 KB per case). Each case runs once to warm up, then again while measured. Run from the repository',
       '// root, built with SALIVO_RUNTIME_TEST=1. Prints one line per case and "OK task" when none leaked.', '',
       '><salivo.std.core::{outln};', '><salivo.std.sys::{heapBytes};', '',
       'global let mut lkHeap0 = 0;', 'global let mut lkSink = 0;', 'global let mut lkFails = 0;',
       'func heap() -> int { return heapBytes(0, 1099511627776); }',
       'func start() { lkHeap0 = heap(); }',
       'func finish(tag: string, n: int) {',
       '    let dh = heap() - lkHeap0;',
       '    if (dh < 65536) { outln($"leak ok {tag} {n}"); } else { lkFails = lkFails + 1; outln($"LEAK {tag}: {dh} bytes over {n} calls"); }',
       '}', 'func leakWork(x: int) -> int { return x + 1; }', '']
for k, (tag, setup, body) in enumerate(cases):
    out.append('func case%d() {' % k)
    if setup:
        out.append('    ' + setup)
    out.append('    for (let mut i = 0; i < %d; i = i + 1) { %s }' % (N, body))
    out.append('    start();')
    out.append('    for (let mut i = 0; i < %d; i = i + 1) { %s }' % (N, body))
    out.append('    finish("%s", %d);' % (tag, N))
    out.append('}')
    out.append('')
out.append('func main() -> int {')
out.append('    rtcfileremove("build/leak_u3.bin");')
for k in range(len(cases)):
    out.append('    case%d();' % k)
out.append('    rtcfileremove("build/leak_u3.bin");')
out.append('    rtcfileremove("build/leak_u3_r.bin");')
out.append('    if (lkFails == 0) { outln("OK task"); }')
out.append('    return lkFails;')
out.append('}')
open(os.path.join(HERE, 'task_leak.sal'), 'w', encoding='utf-8', newline='\n').write('\n'.join(out) + '\n')
print(len(cases), 'cases')
