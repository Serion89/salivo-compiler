"""Phase 8 gate: which salivo_* functions a C runtime file defines on one OS, and whether its #if nesting balances.

    python tests/runtime_feat/c_exports.py FILE.c _WIN32|__linux__|__APPLE__

A ported function must be inactive in C on exactly the OSes where its Salivo module is compiled (main.sal
runtimeModuleNames), and active on the others. Compare the output before and after a port."""
import re,sys
def run(path,defs):
    st=[];act=True;out=[]
    def ev(e):
        e=re.sub(r'/\*.*?\*/','',e).strip()
        e=re.sub(r'defined\s*\(\s*(\w+)\s*\)',lambda m:'1' if m.group(1) in defs else '0',e)
        e=re.sub(r'defined\s+(\w+)',lambda m:'1' if m.group(1) in defs else '0',e)
        e=e.replace('&&',' and ').replace('||',' or ').replace('!',' not ')
        e=re.sub(r'\b[A-Za-z_]\w*\b',lambda m:m.group(0) if m.group(0) in('and','or','not') else ('1' if m.group(0) in defs else '0'),e)
        try: return bool(eval(e))
        except Exception: return False
    for i,l in enumerate(open(path,encoding='utf-8',errors='replace'),1):
        s=l.strip()
        m=re.match(r'#\s*(ifdef|ifndef|if|elif|else|endif)\b(.*)',s)
        if m:
            k,e=m.groups()
            if k in('ifdef','ifndef','if'):
                parent=all(x[0] for x in st)
                c=(e.split()[0] in defs) if k=='ifdef' else (e.split()[0] not in defs) if k=='ifndef' else ev(e)
                st.append([parent and c,c,parent])
            elif k=='elif':
                t=st[-1]; c=(not t[1]) and ev(e); t[0]=t[2] and c; t[1]=t[1] or c
            elif k=='else':
                t=st[-1]; t[0]=t[2] and not t[1]; t[1]=True
            else: st.pop()
            continue
        if all(x[0] for x in st):
            m=re.match(r'^(?:long long|(?:const )?char\s*\*|int64_t|uint64_t|double|int|void|SalivoString|SalivoStrSlice)\s*\*?\s*((?:salivo_|rt)\w+)\s*\(.*\)\s*\{',l)
            if m: out.append(m.group(1))
    return st,out
path=sys.argv[1]; defs=set(sys.argv[2].split(','))
st,out=run(path,defs)
print('unbalanced' if st else 'balanced', len(out))
print(' '.join(sorted(out)))
