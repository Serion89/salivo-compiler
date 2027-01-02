#!/usr/bin/env python3
"""TLS clients and HTTPS (salivo.std.tls, tlsnet, http) against servers that behave well and badly.

    python3 tests/tls/run.py --comp=PATH [--backend=llvm|kiln|both] [--mode=...] [--keep] [name part ...]

Needs Python 3.8 or newer with TLS 1.3 and the openssl command (Windows: the one of Git for Windows; set OPENSSL to its path when it
is not found). The certificates are made new each time. Servers: Python's ssl module; openssl s_server for changes of keys and
renegotiation; Node for HTTP/2 when it is there. What cannot run here is listed as NOT RUN, never as passed.
--sites adds a few servers on the internet, for the system's own list of trusted certificates.
--run=CMD puts CMD before the test program (wine64), --system=NAME takes the expectations of another system.
"""
import concurrent.futures
import os
import re
import select
import shutil
import socket
import ssl
import subprocess
import sys
import tempfile
import threading
import time
import warnings

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
comp, backends, keep, parts = os.environ.get("SALIVO_STAGE3_COMPILER", ""), ["llvm", "kiln"], False, []
system, before, tree = {"win32": "windows", "darwin": "mac"}.get(sys.platform, "linux"), [], ROOT
ready, sites = "", False
for a in sys.argv[1:]:
    if a.startswith("--comp="):
        comp = os.path.abspath(a[7:])
    elif a.startswith("--backend="):
        backends = ["llvm", "kiln"] if a[10:] == "both" else [a[10:]]
    elif a.startswith("--run="):
        before = a[6:].split()
    elif a.startswith("--system="):
        system = a[9:]
    elif a.startswith("--tree="):
        tree = os.path.abspath(a[7:])
    elif a.startswith("--program="):
        ready = os.path.abspath(a[10:])
    elif a == "--sites":
        sites = True
    elif a == "--keep":
        keep = True
    else:
        parts.append(a)

TMP = tempfile.mkdtemp(prefix="salivo_tls_")
has13 = ssl.HAS_TLSv1_3
# what the system under test has
client13 = system == "linux" or (system == "windows" and sys.platform == "win32" and sys.getwindowsversion().build >= 20348)


def find_openssl():
    """Every openssl there is, the best first. Git for Windows has two: s_server of the one in mingw64 does not work with a pipe"""
    found = [os.environ.get("OPENSSL", "")]
    if sys.platform == "win32":
        git = [os.path.dirname(os.path.dirname(shutil.which("git") or ""))] + [os.path.join(os.environ.get(v, ""), *d) for v, d in
              [("ProgramFiles", ["Git"]), ("LocalAppData", ["Programs", "Git"])]]
        found += [os.path.join(g, *d, "openssl.exe") for d in (["usr", "bin"], ["..", "usr", "bin"]) for g in git if g]
    found = [os.path.normpath(p) for p in found + [shutil.which("openssl") or ""] if p and os.path.exists(p)]
    return list(dict.fromkeys(found)) or sys.exit("openssl was not found: set OPENSSL to its path")


OPENSSLS = find_openssl()
OPENSSL = OPENSSLS[0]
S_SERVER = []  # the one whose s_server works; empty: none
NO_SERVER = "s_server of no openssl here finishes a handshake with Python: " + ", ".join(OPENSSLS)


def openssl(*args):
    r = subprocess.run([OPENSSL] + list(args), cwd=TMP, capture_output=True, text=True, errors="replace")
    if r.returncode:
        sys.exit("openssl %s: %s" % (" ".join(args), r.stderr))


def path(name):
    return os.path.join(TMP, name)


# ---- certificates -------------------------------------------------------------------------------------------------------------

def stamp(days):
    return time.strftime("%y%m%d%H%M%SZ", time.gmtime(time.time() + days * 86400))


def issue(name, subject, by, ext, start=-1, end=300, kind="ec"):
    """name.pem and name.key, signed by the authority `by` (its own name: self-signed)"""
    with open(path(name + ".cnf"), "w") as f:
        f.write("[ca]\ndefault_ca=d\n[d]\ndir=.\nnew_certs_dir=.\ndatabase=%s.db\nrand_serial=yes\nserial=%s.srl\ndefault_md=sha256\npolicy=p\nunique_subject=no\n"
                "x509_extensions=e\n[p]\ncommonName=supplied\n[req]\ndistinguished_name=n\n[n]\n[e]\n%s\n" % (name, name, ext.replace(";", "\n").replace("|", ";")))
    open(path(name + ".db"), "w").close()
    with open(path(name + ".srl"), "w") as f:
        f.write("%016X\n" % (int.from_bytes(os.urandom(7), "big") + 1))
    if kind == "rsa":
        openssl("genrsa", "-out", name + ".key", "2048")
    else:
        openssl("ecparam", "-name", "prime256v1", "-genkey", "-noout", "-out", name + ".key")
    openssl("req", "-new", "-key", name + ".key", "-subj", "/CN=" + subject, "-out", name + ".csr", "-config", name + ".cnf")
    sign = ["-selfsign", "-keyfile", name + ".key"] if by == name else ["-cert", by + ".pem", "-keyfile", by + ".key"]
    openssl("ca", "-batch", "-notext", "-config", name + ".cnf", *sign, "-in", name + ".csr", "-out", name + ".pem",
            "-startdate", stamp(start), "-enddate", stamp(end))


CA = "basicConstraints=critical,CA:TRUE;keyUsage=critical,keyCertSign,cRLSign;subjectKeyIdentifier=hash"
LEAF = "basicConstraints=critical,CA:FALSE;keyUsage=critical,digitalSignature;subjectKeyIdentifier=hash;authorityKeyIdentifier=keyid"
SERVER = LEAF + ";extendedKeyUsage=serverAuth"
HERE_SAN = ";subjectAltName=DNS:localhost,IP:127.0.0.1"


def make_certificates():
    issue("ca", "Salivo Test CA", "ca", CA, end=700)
    issue("ca2", "Another Test CA", "ca2", CA, end=700)
    jobs = [("middle", "Salivo Test Middle", "ca", CA), ("good", "good", "ca", SERVER + HERE_SAN),
            ("other", "other", "ca", SERVER + ";subjectAltName=DNS:other.example.test,IP:192.0.2.1"),
            ("wild", "wild", "ca", SERVER + ";subjectAltName=DNS:*.example.test"), ("partwild", "partwild", "ca", SERVER + ";subjectAltName=DNS:f*o.example.test"),
            ("nosan", "localhost", "ca", SERVER), ("wrongca", "wrongca", "ca2", SERVER + HERE_SAN), ("self", "localhost", "self", SERVER.replace(";authorityKeyIdentifier=keyid", "") + HERE_SAN),
            ("usage", "usage", "ca", LEAF + ";extendedKeyUsage=clientAuth" + HERE_SAN),
            ("user", "user", "ca", LEAF + ";extendedKeyUsage=clientAuth"), ("stranger", "stranger", "ca2", LEAF + ";extendedKeyUsage=clientAuth")]
    with concurrent.futures.ThreadPoolExecutor(8) as pool:
        for f in [pool.submit(issue, *j) for j in jobs] + [pool.submit(issue, "expired", "expired", "ca", SERVER + HERE_SAN, -40, -10),
                  pool.submit(issue, "userold", "userold", "ca", LEAF + ";extendedKeyUsage=clientAuth", -40, -10),
                  pool.submit(issue, "future", "future", "ca", SERVER + HERE_SAN, 10, 300),
                  pool.submit(issue, "rsa", "rsa", "ca", SERVER.replace("digitalSignature", "digitalSignature,keyEncipherment") + HERE_SAN, kind="rsa")]:
            f.result()
    issue("chain", "chain", "middle", SERVER + HERE_SAN)
    issue("aia", "aia", "middle", SERVER + HERE_SAN + ";authorityInfoAccess=caIssuers|URI:http://127.0.0.1:%d/middle.cer" % listen(lambda c: (asked.append(1), c.recv(9999), time.sleep(15))))
    # an authority that may not sign for others
    issue("fake", "fake", "good", SERVER + HERE_SAN)
    for name, more in [("chain", "middle"), ("fake", "good")]:
        with open(path(name + "full.pem"), "w") as f:
            f.write(open(path(name + ".pem")).read() + open(path(more + ".pem")).read())
        shutil.copy(path(name + ".key"), path(name + "full.key"))
    with open(path("both.pem"), "w") as f:
        f.write(open(path("ca2.pem")).read() + "text between\n" + open(path("ca.pem")).read())


# ---- servers ------------------------------------------------------------------------------------------------------------------

def pattern(n):
    """n bytes, none of them 0 (the texts of salivo.std.net end there)"""
    return (bytes((i * 7 + i // 11) % 251 + 1 for i in range(min(n, 45056))) * (n // 45056 + 1))[:n]


def check(data):
    h = 7
    for v in data:
        h = (h * 31 + v) % 1000000007
    return h


def listen(serve):
    s = socket.create_server(("127.0.0.1", 0))

    def loop():
        while True:
            try:
                c = s.accept()[0]
            except OSError:
                return
            threading.Thread(target=guard, args=(serve, c), daemon=True).start()
    threading.Thread(target=loop, daemon=True).start()
    return s.getsockname()[1]


def guard(serve, c):
    try:
        c.settimeout(20)
        serve(c)
    except (OSError, ValueError):
        pass
    finally:
        try:
            c.close()
        except OSError:
            pass


def context(cert, low=None, high=None, ca=None, alpn=None):
    warnings.simplefilter("ignore", DeprecationWarning)  # the old versions are the point of one test
    x = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    x.load_cert_chain(path(cert + ".pem"), path(cert + ".key"))
    if high == "old":
        x.set_ciphers("DEFAULT@SECLEVEL=0")
        x.minimum_version = ssl.TLSVersion.TLSv1
        x.maximum_version = ssl.TLSVersion.TLSv1_1
    else:
        if low:
            x.minimum_version = low
        if high:
            x.maximum_version = high
    x.sni_callback = lambda t, name, _: setattr(t, "asked", name)
    if ca:
        x.verify_mode = ssl.CERT_REQUIRED
        x.load_verify_locations(path(ca + ".pem"))
    if alpn:
        x.set_alpn_protocols(alpn)
    return x


def speak(t, raw):
    """The server's side of the tests: one line says what it has to do"""
    line = b""
    while not line.endswith(b"\n"):
        d = t.recv(1)
        if not d:
            return
        line += d
    w = line.decode().split()
    if w[0] == "send":
        t.sendall(pattern(int(w[1])))
        try:
            t.unwrap()
        except (OSError, ValueError):
            pass
    elif w[0] == "cut":  # no closing message, but an orderly end of TCP
        t.sendall(pattern(int(w[1])))
        raw.shutdown(socket.SHUT_WR)
        time.sleep(0.3)
    elif w[0] == "who":
        c = t.getpeercert()
        t.sendall(("you are " + dict(x[0] for x in c["subject"])["commonName"] if c else "nobody").encode())
        t.unwrap()
    elif w[0] == "sni":
        t.sendall(("asked for " + str(getattr(t, "asked", None))).encode())
        t.unwrap()
    elif w[0] == "late":  # the client may have ended its half by now
        time.sleep(0.2)
        t.sendall(pattern(int(w[1])))
        t.unwrap()
    elif w[0] == "echo":
        # both directions at once, in one thread: what came is kept until the client takes it
        t.setblocking(False)
        kept, over, left = bytearray(), False, int(w[1]) if len(w) > 1 else -1
        while kept or not (over or left == 0):
            r, w, _ = select.select([] if over else [t], [t] if kept else [], [], 0 if t.pending() else 20)
            if not r and not w and not t.pending():
                return
            try:
                if not over:
                    d = t.recv(65536)
                    over = not d
                    kept += d
                    left -= len(d)
            except (ssl.SSLWantReadError, ssl.SSLWantWriteError):
                pass
            except ssl.SSLZeroReturnError:
                over = True
            try:
                if kept:
                    del kept[:t.send(bytes(kept[:65536]))]
            except (ssl.SSLWantReadError, ssl.SSLWantWriteError):
                pass
        t.setblocking(True)
        t.unwrap()


def tls(cert, **kw):
    x = context(cert, **kw)

    def serve(c):
        # the descriptor is shared, so `cut` can end TCP under TLS
        raw = c.dup()
        try:
            t = x.wrap_socket(c, server_side=True)
            t.settimeout(20)
            speak(t, raw)
            t.close()
        finally:
            raw.close()
    return listen(serve)


def silent(c):
    while c.recv(1000):
        pass


def plain(c):
    c.recv(1000)
    c.sendall(b"HTTP/1.0 400 Bad Request\r\n\r\nthis is no TLS\r\n")
    time.sleep(0.2)


def proxy(port, how):
    """Passes everything on to the server at `port`, but changes what it says. how: ("cut", n) ends after n bytes; ("flip",) changes
    one byte in the first large record of data; ("cutrecord",) ends in the middle of that; ("slow", n) passes n bytes at a time"""
    def serve(c):
        s = socket.create_connection(("127.0.0.1", port))
        s.settimeout(20)
        threading.Thread(target=lambda: guard(lambda x: [s.sendall(d) for d in iter(lambda: c.recv(65536), b"")], socket.socket()), daemon=True).start()
        sent, pending = 0, b""
        while True:
            d = s.recv(65536)
            if not d:
                break
            if how[0] == "cut":
                d = d[:how[1] - sent]
                c.sendall(d)
                sent += len(d)
                if sent >= how[1]:
                    break
                continue
            if how[0] == "slow":
                for i in range(0, len(d), how[1]):
                    c.sendall(d[i:i + how[1]])
                    time.sleep(0.0005)
                continue
            pending += d
            while len(pending) >= 5 and len(pending) >= 5 + int.from_bytes(pending[3:5], "big"):
                n = 5 + int.from_bytes(pending[3:5], "big")
                r, pending = pending[:n], pending[n:]
                if r[0] == 23 and n > 4500:
                    if how[0] == "flip":
                        r = r[:2000] + bytes([r[2000] ^ 1]) + r[2001:]
                    if how[0] == "cutrecord":
                        c.sendall(r[:3000])
                        c.shutdown(socket.SHUT_WR)
                        time.sleep(0.3)
                        return
                c.sendall(r)
        c.shutdown(socket.SHUT_WR)
        time.sleep(0.2)
        s.close()
    return listen(serve)


def https1(cert):
    """A small HTTP/1.1 server: /N answers with N bytes"""
    x = context(cert, alpn=["http/1.1"])

    def serve(c):
        t = x.wrap_socket(c, server_side=True)
        data = b""
        while True:
            while b"\r\n\r\n" not in data:
                d = t.recv(65536)
                if not d:
                    return
                data += d
            head, data = data.split(b"\r\n\r\n", 1)
            n = int(head.split()[1][1:])
            right = b"\r\nhost: localhost:%d\r\n" % t.getsockname()[1] in head.lower() + b"\r\n"
            t.sendall(b"HTTP/1.1 " + (b"200 OK" if right else b"400 Wrong Host") + b"\r\ncontent-type: text/plain\r\ncontent-length: %d\r\n\r\n" % n + pattern(n))
    return listen(serve)


NODE = """
const h2 = require('http2'), fs = require('fs'), d = process.argv[2] + '/';
const s = h2.createSecureServer({ key: fs.readFileSync(d + 'good.key'), cert: fs.readFileSync(d + 'good.pem') });
function body(n) { const b = Buffer.alloc(n); for (let i = 0; i < n; i++) { const k = i % 45056; b[i] = (k * 7 + Math.floor(k / 11)) % 251 + 1; } return b; }
s.on('stream', (t, h) => { t.respond({ ':status': h[':scheme'] === 'https' && h[':authority'] === 'localhost:' + s.address().port ? 200 : 400, 'content-type': 'text/plain' }); t.end(body(+h[':path'].slice(1))); });
s.listen(0, '127.0.0.1', () => console.log(s.address().port));
"""
# ---- databases, as far as the drivers of salivo.std.db and salivo.std.mongo need them. What they see that must not happen is kept in
# `seen`: a byte after a refused TLS, a request to cancel in plain text
seen, calls, wakes = [], [], {}


def need(c, n):
    d = b""
    while len(d) < n:
        p = c.recv(n - len(d))
        if not p:
            raise OSError("the client is gone")
        d += p
    return d


def postgres(cert="good", offer=b"S", extra=b"", cut=False, **kw):
    x = context(cert, **kw)

    def msg(kind, body):
        return kind + (len(body) + 4).to_bytes(4, "big") + body

    def rows(values):
        return (msg(b"T", b"\0\1a\0" + b"\0" * 18) + b"".join(msg(b"D", b"\0\1" + len(v).to_bytes(4, "big") + v) for v in values)
                + msg(b"C", b"SELECT %d\0" % len(values)) + msg(b"Z", b"I"))

    def serve(c):
        calls.append("postgres")
        n = int.from_bytes(need(c, 4), "big")
        code = int.from_bytes(need(c, 4), "big")
        plain = True
        if code == 80877103:
            c.sendall(offer + extra)
            if offer != b"S":
                seen.append("after a refused TLS: %r" % c.recv(100)) if c.recv(1) else None
                return
            c = x.wrap_socket(c, server_side=True)
            c.settimeout(20)
            plain = False
            n = int.from_bytes(need(c, 4), "big")
            code = int.from_bytes(need(c, 4), "big")
        rest = need(c, n - 8)
        if code == 80877102:
            seen.append("cancel in plain text") if plain else calls.append("cancel")
            wakes[rest].set()  # its key: process and secret
            # the client waits until we close. If it goes first, the bytes of TLS that it did not read can cost the request (Windows)
            c.settimeout(0.3)
            try:
                seen.append("who asked to stop a query closed before the server: %r" % c.recv(1))
            except socket.timeout:
                pass
            except OSError as e:
                seen.append("who asked to stop a query closed before the server: %s" % e)
            return
        who = rest.split(b"\0")
        c.sendall(msg(b"R", b"\0\0\0\3"))
        kind, n = need(c, 1), int.from_bytes(need(c, 4), "big")
        password = need(c, n - 4)[:-1]
        if (who[1], password, who[3]) not in ((b"u", b"p", b"shop"), (b"u", b"p?w", b"shop")):
            c.sendall(msg(b"E", b"C28P01\0Mwrong %s %s %s\0\0" % (who[1], password, who[3])))
            return
        key = os.urandom(8)
        wake = wakes[key] = threading.Event()
        c.sendall(msg(b"R", b"\0\0\0\0") + msg(b"K", key) + msg(b"Z", b"I"))
        while True:
            kind, n = need(c, 1), int.from_bytes(need(c, 4), "big")
            sql = need(c, n - 4)[:-1].decode()
            if kind == b"X":
                return
            if sql == "cut":  # TCP ends in the middle of the answer, without a word of TLS
                c.sendall(rows([b"x" * 100000])[:50000])
                socket.socket(fileno=os.dup(c.fileno())).shutdown(socket.SHUT_RDWR)
                return
            if sql == "slow":
                wake.wait(10)
                wake.clear()
                c.sendall(msg(b"E", b"C57014\0Mcanceled\0\0") + msg(b"Z", b"I"))
            elif sql.startswith("big"):
                c.sendall(rows([b"<" + b"y" * 3000000 + b">", b"end"]))
            else:
                c.sendall(rows([b"tls" if not plain else b"plain", str(len(sql)).encode()]))
    return listen(serve)


def mysql(cert="good", offer=True):
    x = context(cert)

    def send(c, seq, body):
        c.sendall(len(body).to_bytes(3, "little") + bytes([seq]) + body)

    def read(c):
        h = need(c, 4)
        return h[3], need(c, int.from_bytes(h[:3], "little"))

    def serve(c):
        calls.append("mysql")
        caps = 1 | 4 | 0x200 | 0x2000 | 0x8000 | 0x80000 | 0x200000 | 0x1000000 | (0x800 if offer else 0)
        send(c, 0, b"\x0a8.4.0\0" + b"\1\0\0\0" + b"12345678" + b"\0" + (caps & 0xffff).to_bytes(2, "little") + b"\xff\2\0"
             + (caps >> 16).to_bytes(2, "little") + b"\x15" + b"\0" * 10 + b"123456789012\0" + b"caching_sha2_password\0")
        seq, d = read(c)
        plain = True
        if int.from_bytes(d[:4], "little") & 0x800:
            if len(d) != 32:
                seen.append("more than the request for TLS in plain text: %d bytes" % len(d))
            c = x.wrap_socket(c, server_side=True)
            c.settimeout(20)
            plain = False
            seq, d = read(c)
        elif not offer:
            seen.append("a login without TLS")
        send(c, seq + 1, b"\1\4")  # the password itself is wanted
        seq, d = read(c)
        if d != b"p\0":
            send(c, seq + 1, b"\xff\x15\4#28000wrong password %r" % d)
            return
        send(c, seq + 1, b"\0\0\0\2\0\0\0")
        while True:
            seq, d = read(c)
            if d[:1] == b"\1":
                return
            v = b"plain" if plain else b"tls"
            send(c, 1, b"\1")
            send(c, 2, b"\3def\0\0\0\1a\0\x0c\xff\0\0\1\0\0\xfd\0\0\0\0\0")
            send(c, 3, bytes([len(v)]) + v)
            send(c, 4, b"\xfe\0\0\2\0\0\0")
    return listen(serve)


def mongo(cert="good"):
    x = context(cert)

    def serve(c):
        calls.append("mongo")
        if c.recv(1, socket.MSG_PEEK) != b"\x16":
            seen.append("MongoDB without TLS")
            return
        c = x.wrap_socket(c, server_side=True)
        c.settimeout(20)
        while True:
            h = need(c, 16)
            need(c, int.from_bytes(h[:4], "little") - 16)
            doc = b"\x11\0\0\0\x01ok\0\0\0\0\0\0\0\xf0\x3f\0"
            body = b"\0\0\0\0\0" + doc
            c.sendall((16 + len(body)).to_bytes(4, "little") + b"\1\0\0\0" + h[4:8] + (2013).to_bytes(4, "little") + body)
    return listen(serve)


children, asked = [], []


def node_server():
    node = shutil.which("node")
    if not node:
        return 0
    with open(path("srv.js"), "w") as f:
        f.write(NODE)
    p = subprocess.Popen([node, path("srv.js"), TMP], stdout=subprocess.PIPE, text=True)
    children.append(p)
    return int(p.stdout.readline())


def s_server(version, lines):
    """openssl s_server for one connection. lines: what it gets on its standard input once the client has written: text to send, or a
    letter of its own (K: new keys and the other side has to follow, k: new keys, r: negotiate again)"""
    if not S_SERVER:
        return 0
    with socket.create_server(("127.0.0.1", 0)) as s:
        port = s.getsockname()[1]
    p = subprocess.Popen([S_SERVER[0], "s_server", "-accept", "127.0.0.1:%d" % port, "-cert", path("good.pem"), "-key", path("good.key"), version, "-naccept", "1"],
                         stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, bufsize=0)
    children.append(p)
    ok = threading.Event()

    def talk():
        seen = b""
        while b"ACCEPT" not in seen:
            d = p.stdout.read(1)
            if not d:
                return
            seen += d
        ok.set()
        while b"go!" not in seen:
            d = p.stdout.read(1)
            if not d:
                return
            seen += d
        try:
            for x in lines:
                p.stdin.write(x.encode() + b"\n")
                p.stdin.flush()
                time.sleep(0.25)
        except OSError:
            pass
        while p.stdout.read(4096):
            pass
    threading.Thread(target=talk, daemon=True).start()
    return port if ok.wait(5) else 0


def find_server():
    """Tries s_server with Python as the client, so that a fault of it does not look like one of Salivo"""
    for p in OPENSSLS:
        S_SERVER[:] = [p]
        try:
            x = ssl.create_default_context(cafile=path("ca.pem"))
            with x.wrap_socket(socket.create_connection(("127.0.0.1", s_server("-tls1_2", ["hello"])), 5), server_hostname="localhost") as t:
                t.sendall(b"go!\n")
                if t.recv(5) == b"hello":
                    return
        except (OSError, ValueError, OverflowError):
            pass
    S_SERVER.clear()


# ---- the tests ----------------------------------------------------------------------------------------------------------------

programs, results, out_lock = {}, {"PASS": 0, "FAIL": 0, "NOT RUN": 0}, threading.Lock()


def run(backend, args, env=None, limit=60):
    e = dict(os.environ)
    e.update(env or {})
    try:
        r = subprocess.run(before + [programs[backend]] + [str(a) for a in args], capture_output=True, text=True, errors="replace", timeout=limit, env=e, cwd=TMP)
    except subprocess.TimeoutExpired:
        return "HANGS after %d s" % limit
    return r.stdout.replace("\r\n", "\n") + ("" if r.returncode == 0 else "exit %d %s" % (r.returncode, r.stderr[-500:]))


tests = []


def test(name, expect, *args, when=True, why="", env=None, limit=60):
    """expect: a regular expression for the whole output, or a function that gives "" or what is wrong"""
    tests.append((name, expect, args, when, why, env, limit))


def one(t, backend):
    name, expect, args, when, why, env, limit = t
    if not when:
        return "NOT RUN", name, why
    got = run(backend, args, env, limit)
    if name.startswith("internet: ") and re.match(r"ConnectFailed|Timeout", got):
        return "NOT RUN", name, got.strip()
    if callable(expect):
        bad = expect(got)
    else:
        bad = "" if re.fullmatch(expect, got, re.S) else "expected " + expect
    return ("FAIL", name, bad + "\n      got " + got.replace("\n", "\n          ")) if bad else ("PASS", name, "")


def both_apis(name, expect, *args, **kw):
    test(name + " (tasks)", expect, "get", *args, **kw)
    test(name + " (blocking)", expect, "net", *args, **kw)


def define():
    ca = path("ca.pem")
    v12, v13 = ssl.TLSVersion.TLSv1_2, ssl.TLSVersion.TLSv1_3
    best = r"TLSv1\.3" if client13 and has13 else r"TLSv1\.2"
    no13 = "the two sides have no TLS 1.3 together here"
    both13 = client13 and has13

    def ok(version, n=5000, alpn="", end="(Eof|end)"):
        return r"connected %s \[%s\] certificate \d{3,4} cipher \S+\nread %d %d %s\n" % (version, alpn, n, check(pattern(n)), end)

    def refuse(kind, text=""):
        return r"%s: [^\n]*%s[^\n]*\n" % (kind, text)
    good = tls("good")
    both_apis("valid certificate", ok(best), "localhost", good, ca)
    both_apis("an address as the host", ok(best), "127.0.0.1", good, ca)
    both_apis("TLS 1.2 only", ok(r"TLSv1\.2"), "localhost", tls("good", high=v12), ca)
    if has13:
        only13 = tls("good", low=v13)
        if client13:
            both_apis("TLS 1.3 only", ok(r"TLSv1\.3"), "localhost", only13, ca)
        elif system == "mac":
            both_apis("TLS 1.3 only", refuse("HandshakeFailed", "limit on the Mac"), "localhost", only13, ca)
        else:
            both_apis("TLS 1.3 only", refuse("HandshakeFailed"), "localhost", only13, ca)
    else:
        test("TLS 1.3 only", "", when=False, why="this Python has no TLS 1.3")
    test("an RSA certificate", ok(best), "get", "localhost", tls("rsa"), ca)
    test("a chain over a middle authority", ok(best), "get", "localhost", tls("chainfull"), ca)
    both_apis("a chain without its middle", refuse("CertificateUntrusted"), "localhost", tls("chain"), ca)
    # The address of the missing certificate stands in the other one. Asking there would let a server send its clients anywhere.
    # It never answers, so a client that asks also shows whether its time limit holds: Wine does ask
    both_apis("the address of a missing certificate", refuse("Timeout", "in time") if before else refuse("CertificateUntrusted"), "localhost", tls("aia"), ca, "ms=1500", limit=6)
    both_apis("nobody asks at that address", lambda g: "" if before or not asked else "%d connections" % len(asked), "localhost", tls("aia"), ca, "ms=1500")
    test("several trusted authorities", ok(best), "get", "localhost", good, path("both.pem"))
    both_apis("expired", refuse("CertificateExpired", "certificate of localhost"), "localhost", tls("expired"), ca)
    both_apis("not valid yet", refuse("CertificateExpired", "certificate of localhost"), "localhost", tls("future"), ca)
    both_apis("self-signed", refuse("CertificateUntrusted", "certificate of localhost"), "localhost", tls("self"), ca)
    both_apis("another authority", refuse("CertificateUntrusted"), "localhost", tls("wrongca"), ca)
    both_apis("the trusted ones of the system", refuse("CertificateUntrusted"), "localhost", good, "system")
    both_apis("another host", refuse("HostnameMismatch", "certificate of localhost"), "localhost", tls("other"), ca)
    test("another address", refuse("HostnameMismatch"), "get", "127.0.0.1", tls("other"), ca)
    test("a certificate that names only its subject", refuse("HostnameMismatch"), "get", "localhost", tls("nosan"), ca)
    test("a certificate that is for clients", refuse("CertificateUntrusted"), "get", "localhost", tls("usage"), ca)
    test("signed by a certificate that is no authority", refuse("CertificateUntrusted"), "get", "localhost", tls("fakefull"), ca)
    test("the server gets the name of the host", r"connected [^\n]+\nasked for localhostread \d+ \d+ Eof\n", "get", "localhost", good, ca, "say=sni", "show=1")
    test("the server gets no address as a name", r"connected [^\n]+\nasked for Noneread \d+ \d+ Eof\n", "get", "127.0.0.1", good, ca, "say=sni", "show=1")
    wild = tls("wild")
    test("wildcard", ok(best), "get", "127.0.0.1", wild, ca, "name=a.example.test")
    test("wildcard, in capitals and with a dot", ok(best), "get", "127.0.0.1", wild, ca, "name=A.Example.Test.")
    test("wildcard, two names deep", refuse("HostnameMismatch"), "get", "127.0.0.1", wild, ca, "name=a.b.example.test")
    test("wildcard, no name before it", refuse("HostnameMismatch"), "get", "127.0.0.1", wild, ca, "name=example.test")
    if system == "linux":
        test("wildcard inside a name", refuse("HostnameMismatch"), "get", "127.0.0.1", tls("partwild"), ca, "name=foo.example.test")
    for bad in ["self", "expired", "other", "wrongca"]:
        test("no check: " + bad, ok(best), "get", "localhost", tls(bad), "skip")
    try:
        old = tls("good", high="old")
    except (ssl.SSLError, ValueError):
        old = 0
    test("old versions of the server", refuse("HandshakeFailed"), "get", "localhost", old, ca, when=old, why="this Python has no TLS 1.0 and 1.1")
    if both13:
        test("at least 1.3, with 1.3", ok(r"TLSv1\.3"), "get", "localhost", good, ca, "min=13")
        test("at least 1.3, server has 1.2", refuse("HandshakeFailed"), "get", "localhost", tls("good", high=v12), ca, "min=13")
    elif not client13:
        # Wine says that it is a Windows with TLS 1.3, but has none
        test("at least 1.3", refuse("HandshakeFailed", "no version in common") if before else refuse("Unsupported", "TLS 1.3"), "get", "localhost", good, ca, "min=13")
    names = tls("good", alpn=["h2", "x1"])
    test("ALPN: the server chooses", ok(best, alpn="x1"), "get", "localhost", names, ca, "alpn=zz,x1")
    test("ALPN: both, the server's first", ok(best, alpn="h2"), "get", "localhost", names, ca, "alpn=x1,h2")
    test("ALPN: nothing in common", lambda g: "" if re.fullmatch(ok(best) + "|" + refuse("HandshakeFailed"), g) else "neither goes on without a name nor refuses", "get", "localhost", names, ca, "alpn=zz")
    # certificates of clients
    asks = tls("good", high=v12, ca="ca")
    who = r"connected TLSv1\.%d \[\] certificate \d+ cipher \S+\n" + "you are user"
    user = ["cert=" + path("user.pem"), "key=" + path("user.key")]
    if system == "linux" or sys.platform == "win32":
        test("client certificate, 1.2", who % 2 + r"read 12 \d+ Eof\n", "get", "localhost", asks, ca, "say=who", "show=1", *user)
        test("client certificate, 1.3", who % 3 + r"read 12 \d+ Eof\n", "get", "localhost", tls("good", low=v13, ca="ca") if has13 else 0, ca, "say=who", "show=1", *user, when=has13, why=no13)
        test("client certificate of a stranger", lambda g: "" if "HandshakeFailed" in g or ("read 0" in g and "reason" in g) else "not refused", "get", "localhost", tls("good", ca="ca"), ca, "say=who",
             "cert=" + path("stranger.pem"), "key=" + path("stranger.key"))
        test("a key that does not fit", r"cert InvalidArgument: [^\n]+\nInvalidArgument: [^\n]+\n", "get", "localhost", asks, ca, "cert=" + path("user.pem"), "key=" + path("good.key"))
    else:
        test("client certificate", r"cert Unsupported: [^\n]+\nUnsupported: [^\n]+\n", "get", "localhost", asks, ca, *user, when=system == "mac", why="Wine has no store for keys")
    test("no client certificate, 1.2", refuse("HandshakeFailed"), "get", "localhost", asks, ca)
    if both13:
        test("no client certificate, 1.3", r"connected [^\n]+\n(write [^\n]+\n)?read 0 7 \w+\nreason [^\n]+\n" +
             # the server closes while our data is under way. Windows then throws away what has arrived, the reason with it
             (r"|connected [^\n]+\n(write [^\n]+\n)?read 0 7 ConnectionReset\n" if system == "windows" else ""), "get", "localhost", tls("good", low=v13, ca="ca"), ca)
    # broken connections
    for n in [0, 1, 60, 700]:
        both_apis("cut off after %d bytes of the handshake" % n, refuse("HandshakeFailed"), "localhost", proxy(good, ("cut", n)) if n else listen(lambda c: c.recv(1000)), ca)
    both_apis("a server without TLS", refuse("HandshakeFailed"), "localhost", listen(plain), ca)
    both_apis("a server that says nothing", refuse("Timeout", "in time"), "localhost", listen(silent), ca, "ms=600")
    gone = socket.create_server(("127.0.0.1", 0))
    nobody = gone.getsockname()[1]
    gone.close()
    both_apis("nobody there", refuse("ConnectFailed"), "localhost", nobody, ca)
    both_apis("a clean end after nothing", ok(best, 0), "localhost", good, ca, "say=send 0")
    both_apis("an end without the closing message", ok(best, 9000, end="(Truncated|error)") + r"reason [^\n]*data may be missing\n", "localhost", good, ca, "say=cut 9000")
    both_apis("an end in the middle of a record", r"connected [^\n]+\nread 0 7 (Truncated|error)\nreason [^\n]*data may be missing\n", "localhost", proxy(good, ("cutrecord",)), ca, "say=send 9000")
    for v, k in [(v12, "1.2")] + ([(v13, "1.3")] if both13 else []):
        both_apis("a changed byte, " + k, r"connected [^\n]+\nread 0 7 (ConnectionReset|error)\nreason the TLS connection failed[^\n]+\n", "localhost", proxy(tls("good", low=v, high=v), ("flip",)), ca, "say=send 9000")
    both_apis("a few bytes at a time", ok(best, 3000), "localhost", proxy(good, ("slow", 7)), ca, "say=send 3000")
    # much data
    both_apis("5 MB", ok(best, 5000000), "localhost", good, ca, "say=send 5000000")
    mac = system == "mac"
    # the Mac cannot end its sending half alone, so there the server ends by itself
    test("3 MB in both directions, the server ends", lambda g: "" if re.search(r"\nread 3000000 \d+ Eof\nshutdown after the end\n$", g) and check(bytes((v * 7 + v % 50000 // 3) & 255 for v in range(3000000))) == int(re.findall(r"read 3000000 (\d+)", g)[0]) else "the echo is different",
         "duplex", "localhost", good, ca, "n=3000000", "say=echo 3000000")
    ended = [r"not ended Unsupported: the Mac cannot [^\n]+\n", r"not ended Unsupported\n"] if mac else [r"ended\n"] * 2
    for how, end in zip(["tls", "tcp"], ended):
        test("the sending half ends first (%s)" % how, r"connected [^\n]+\n" + end + ok(best, 3000, end="Eof").split(r"\n", 1)[1], "half", "localhost", good, ca, "with=" + how)
    test("3 MB in both directions at once", lambda g: "" if re.search(r"\nread 3000000 \d+ Eof\n$", g) and check(bytes((v * 7 + v % 50000 // 3) & 255 for v in range(3000000))) == int(g.split()[-2]) else "the echo is different",
         "duplex", "localhost", good, ca, "n=3000000", when=not mac, why="the Mac cannot end the sending half alone")
    test("cancelled while it waits", r"connected [^\n]+\n(waiting read Cancelled\ntask Timeout|task Timeout\nwaiting read Cancelled)\n" + ok(best, 3000).split(r"\n", 1)[1] + r"(handshake Cancelled\ntask Timeout|task Timeout\nhandshake Cancelled)\n",
         "cancel", "localhost", good, ca, "silent=%d" % listen(silent))
    # Wine: also Os, with and without TLS
    test("closed while another task waits", r"connected [^\n]+\nwaiting read " + ("(Os|Closed)" if before else "Closed") + r"\nwrite \w+\nno info\n", "close", "localhost", good, ca)
    test("wrong uses", r"empty list InvalidArgument[^\n]+\nafter that InvalidArgument[^\n]+\ndamaged InvalidArgument[^\n]+\nno file InvalidArgument[^\n]+\ntime InvalidArgument[^\n]+\nempty name InvalidArgument[^\n]+\n"
         r"not a key (InvalidArgument|Unsupported)[^\n]+\nin use InvalidArgument[^\n]+\ntwice InvalidArgument\nplain InvalidArgument\nplain has no reason\nno name InvalidArgument\nclosed Closed\n", "misuse", "localhost", good, ca)
    # messages after the handshake
    for letter, what in [("K", "the server changes the keys and asks for new ones"), ("k", "the server changes the keys")]:
        port = {b: s_server("-tls1_3", ["before", letter, "after", "Q"]) for b in backends} if both13 else 0
        test(what, lambda g: "" if "before\nafter\nread 13 " in g else "the data is not complete", "get", "localhost", port, ca, "say=go!", "show=1", when=both13 and all(port.values()), why=NO_SERVER if both13 else no13)
    port = {b: s_server("-tls1_2", ["before", "r", "after", "Q"]) for b in backends}
    test("the server wants to negotiate again", lambda g: "" if "before\n" in g and "HANGS" not in g and "exit" not in g and re.search(r"read \d+ \d+ \w+\n", g) else "neither goes on nor ends with an error",
         "get", "localhost", port, ca, "say=go!", "show=1", when=all(port.values()), why=NO_SERVER)
    # a server that waits for the answer to its wish before it says anything more
    port = {b: s_server("-tls1_2", ["before", "r"]) for b in backends}
    test("the server waits for the new negotiation", r"connected [^\n]+\nbefore\nread 7 \d+ \w+\n(reason [^\n]+\n)?", "get", "localhost", port, ca, "say=go!", "show=1", when=all(port.values()), why=NO_SERVER)
    # HTTPS
    h1 = https1("good")

    def page(version, port, n):
        return (r"%s https 200 %d %d\n" % (version, n, check(pattern(n)))) * 2
    test("HTTPS, HTTP/1.1", page(r"HTTP/1\.1", h1, 70000), "https", "localhost", h1, ca, "path=/70000")
    test("HTTPS, another host", refuse("HostnameMismatch"), "https", "localhost", https1("other"), ca, "path=/10")
    test("HTTPS, untrusted", refuse("CertificateUntrusted"), "https", "localhost", h1, "system", "path=/10")
    test("HTTPS, a server without TLS", refuse("HandshakeFailed"), "https", "localhost", listen(plain), ca, "path=/10")
    h2 = node_server()
    define_databases(ca)
    # a site that is not reached tells nothing about us
    for host, expect in [("example.com", r"(HTTP/\S+ https 200 \d+ \d+\n){2}"), ("expired.badssl.com", refuse("CertificateExpired")),
                         ("wrong.host.badssl.com", refuse("HostnameMismatch")), ("self-signed.badssl.com", refuse("CertificateUntrusted"))] if sites else []:
        test("internet: " + host, expect, "https", host, 443, "system", "path=/")
    test("HTTPS, HTTP/2", page(r"HTTP/2", h2, 900000), "https", "localhost", h2, ca, "path=/900000", when=h2, why="there is no node")
    test("HTTPS, HTTP/2 server asked for 1.1", lambda g: "" if re.match(r"HandshakeFailed|HTTP/1\.1 https", g) or "no answer" in g else "?", "https", "localhost", h2, ca, "path=/10", "alpn=http/1.1", when=h2, why="there is no node")
    # the system's TLS is missing
    if sys.platform == "linux" and system == "linux":
        both_apis("trusted by the system", ok(best), "localhost", good, "system", env={"SSL_CERT_FILE": ca})
        os.makedirs(path("nolib"))
        open(path("nolib/libssl.so.3"), "w").close()
        test("no OpenSSL", r"skip Unavailable: [^\n]+\nUnavailable: TLS needs OpenSSL 3: libssl\.so\.3 was not found[^\n]+\n", "get", "localhost", good, "skip", env={"LD_LIBRARY_PATH": path("nolib")})
        os.makedirs(path("oldlib"))
        with open(path("oldlib/x.c"), "w") as f:
            f.write("int SSL_new;\n")
        cc = shutil.which("clang") or shutil.which("cc")
        made = cc and subprocess.run([cc, "-shared", "-fPIC", "-o", path("oldlib/libssl.so.3"), path("oldlib/x.c")]).returncode == 0
        test("an OpenSSL without the functions", r"skip Unavailable: [^\n]+\nUnavailable: [^\n]+has no function \w+\n", "get", "localhost", good, "skip", env={"LD_LIBRARY_PATH": path("oldlib")}, when=made, why="no C compiler")
    # memory: a later group of connections must not need more
    where = tls("good")
    test("400 connections", r"good 400\n(rss \d+\n)?", "loop", "localhost", where, ca, "n=400")


def define_databases(ca):
    pg, my, mg = postgres(), mysql(), mongo()

    def db(name, expect, url, sql="a;;bc", *more):
        test("database: " + name, expect, "db", url, sql, "-", *more)

    def sql(port, rest, scheme="postgres", user="u:p"):
        return "%s://%s@localhost:%d/shop%s" % (scheme, user, port, rest)
    good = r"rows 2 tls 1\nrows 2 tls 2\nclosed\n"
    plain = r"rows 2 plain 1\nrows 2 plain 2\nclosed\n"
    none = r"no pool: [^\n]*%s[^\n]*\n"
    root = "&sslrootcert=" + ca.replace("\\", "/")
    db("sslmode=require", good, sql(pg, "?sslmode=require" + root))
    db("sslmode=verify-full, the file first", good, sql(pg, "?" + root[1:].replace("/", "%2F") + "&sslmode=verify-full"))
    db("big answers", r"rows 2 3000002<> end\nrows 2 tls 1\nclosed\n", sql(pg, "?sslmode=require" + root), "big;;a")
    db("without options", plain, sql(pg, ""))
    db("sslmode=disable", plain, sql(pg, "?sslmode=disable"))
    db("a ? in the password", plain, sql(pg, "", user="u:p?w"))
    db("a ? in the password, with options", good, sql(pg, "?sslmode=require" + root, user="u:p?w"))
    db("no certificate authority", none % "sslrootcert=", sql(pg, "?sslmode=require"))
    db("another host", none % "sslrootcert=", sql(postgres("other"), "?sslmode=require" + root))
    db("expired", none % "sslrootcert=", sql(postgres("expired"), "?sslmode=require" + root))
    db("sslmode=unsafe-skip-verify", good, sql(postgres("other"), "?sslmode=unsafe-skip-verify"))
    db("PostgreSQL without TLS", none % "does not offer TLS", sql(postgres(offer=b"N"), "?sslmode=require" + root))
    db("forged plain text before TLS", none % "", sql(postgres(extra=b"R\0\0\0\x08\0\0\0\0"), "?sslmode=require" + root))
    db("cut off in an answer", r"error connection lost[^\n]*\nrows 2 tls 1\nclosed\n", sql(pg, "?sslmode=require" + root), "cut;;a")
    db("a query that is stopped", r"error query timed out\nrows 2 tls 1\nclosed\n", sql(pg, "?sslmode=require" + root), "slow;;a", "ms=300")
    db("from a task", # the other task ends before or after the first answer, but never waits for the slow one
       r"(rows 2 tls 1\nticks|ticks\nrows 2 tls 1)\nerror query timed out\nrows 2 tls 1\nclosed\n", sql(pg, "?sslmode=require" + root), "a;;slow;;a", "ms=1000", "task=1")
    def tried(name, expect, *args):
        test("database: with an Error, " + name, expect, *args)

    tried("rows", r"rows 2\n", "dbtry", sql(pg, "?sslmode=require" + root), "a", "-")
    tried("another host", r"db: Unreachable \(ConnectFailed\): [^\n]*certificate[^\n]*\n", "dbtry", sql(postgres("other"), "?sslmode=require" + root), "a", "-")
    tried("cut off in an answer", r"db: Unreachable \(ConnectionLost\): connection lost[^\n]*\n", "dbtry", sql(pg, "?sslmode=require" + root), "cut", "-")
    tried("a query that is stopped", r"db: Timeout \(QueryTimeout\): query timed out\n", "dbtry", sql(pg, "?sslmode=require" + root), "slow", "-", "ms=300")
    db("MySQL", r"rows 1 tls\nrows 1 tls\nclosed\n", sql(my, "?sslmode=require" + root, "mysql"))
    db("MySQL, no certificate authority", none % "sslrootcert=", sql(my, "?sslmode=require", "mysql"))
    db("MySQL without TLS", none % "does not offer TLS", sql(mysql(offer=False), "?sslmode=require" + root, "mysql"))
    # refused before anything is sent
    closed = listen(lambda c: seen.append("a connection with a refused URL"))
    for what, text, rest in [("sslmode=prefer", "refused", "?sslmode=prefer"), ("sslmode=allow", "refused", "?sslmode=allow"), ("another sslmode", "not on", "?sslmode=on"),
                             ("sslmode twice", "twice", "?sslmode=require&sslmode=disable"), ("an unknown option", "unknown option: sslcert", "?sslmode=require&sslcert=x"),
                             ("a word alone", "unknown option: tls", "?tls"), ("a file without TLS", "needs sslmode=require", "?sslrootcert=x"),
                             ("a file that is missing", "cannot be used", "?sslmode=require&sslrootcert=/no/such/file")]:
        db("refused: " + what, none % text, sql(closed if "missing" not in what else pg, rest))
    db("refused: without dbEnableTls", none % r"dbEnableTls\(\)", sql(closed, "?sslmode=require"), "a", "tls=no")

    def mongodb(name, expect, port, rest, *more):
        test("database: MongoDB, " + name, expect, "mongo", "mongodb://localhost:%d/%s" % (port, rest), "-", "-", *more)
    fails = r"no connection: [^\n]*%s[^\n]*\n"
    file = ca.replace("\\", "/")
    mongodb("tls=true", r"pong\n", mg, "?retryWrites=true&tls=true&tlsCAFile=" + file)
    mongodb("TLS=true", r"pong\n", mg, "?TLS=true&tlscafile=" + file)
    mongodb("no certificate authority", fails % "tlsCAFile", mg, "?tls=true")
    mongodb("another host", fails % "", mongo("other"), "?tls=true&tlsCAFile=" + file)
    mongodb("tlsInsecure=true", r"pong\n", mongo("other"), "?ssl=true&tlsInsecure=true")
    mongodb("a file without tls=true", fails % "need tls=true", closed, "?tlsCAFile=" + file)
    mongodb("an option that is not there", fails % "not supported", closed, "?tls=true&tlsCertificateKeyFile=x")
    mongodb("without dbEnableTls", fails % r"dbEnableTls\(\)", closed, "?tls=true", "tls=no")
    tried("MongoDB", r"true\n", "mongotry", "mongodb://localhost:%d/?tls=true&retryWrites=true&tlsCAFile=%s" % (mg, file), "-", "-")
    tried("MongoDB, another host", r"mongo: Unreachable \(ConnectFailed\): [^\n]*\n", "mongotry", "mongodb://localhost:%d/?tls=true&tlsCAFile=%s" % (mongo("other"), file), "-", "-")


def databases():
    """After the tests: what no server may have seen, and that the request to stop a query came encrypted"""
    if not any("database: " in t[0] for t in tests if not parts or any(p in t[0] for p in parts)):
        return
    if any("a query that is stopped" in t[0] for t in tests if not parts or any(p in t[0] for p in parts)) and "cancel" not in calls:
        seen.append("no request to stop the query")
    tell(("FAIL", "database: what the servers saw", "\n      ".join(seen)) if seen else ("PASS", "database: what the servers saw", ""), "all")


def memory(backend):
    """The resident memory after many connections compared with few. Half a kilobyte for each connection is a leak"""
    port = tls("good")
    if sys.platform != "linux" or before:
        return "NOT RUN", "memory of 800 connections", "only on Linux"
    got = [run(backend, ["loop", "localhost", port, path("ca.pem"), "n=%d" % n], limit=200) for n in (200, 1000)]
    size = [re.fullmatch(r"good (200|1000)\nrss (\d+)\n", g) for g in got]
    if not all(size):
        return "FAIL", "memory of 800 connections", " ".join(got)
    a, b = [int(m[2]) for m in size]
    grown = b - a
    return ("PASS", "memory of 800 connections: %+d KB" % grown, "") if grown < 300 else ("FAIL", "memory of 800 connections", "%d KB more" % grown)


def compile_client(b):
    exe = path("client_%s.exe" % b)
    src = path("client_%s.sal" % b)
    shutil.copy(os.path.join(HERE, "client.sal"), src)
    env = dict(os.environ, SALIVO_BACKEND=b, SALIVO_RUNTIME_TEST="1", SALIVO_SOURCE_FILE=src, SALIVO_BOOTSTRAP_OUTPUT=exe,
               SALIVO_STAGE3_DIR=os.path.join(tree, "compiler", "stage3"), SALIVO_STD_DIR=os.path.join(tree, "std"))
    c = subprocess.run([comp], env=env, capture_output=True, text=True, errors="replace")
    if not os.path.exists(exe):
        print((c.stdout + c.stderr)[-3000:])
        sys.exit("the client does not compile [%s]" % b)
    programs[b] = exe


def tell(r, backend):
    with out_lock:
        results[r[0]] += 1
        print("%-7s %s [%s]%s" % (r[0], r[1], backend, ("\n      " + r[2]) if r[2] else ""), flush=True)


# ---- the tests run here; server.py takes everything above

try:
    with concurrent.futures.ThreadPoolExecutor(3) as pool:
        jobs = [pool.submit(make_certificates)]
        if ready:
            backends = ["given"]
            programs["given"] = ready
        else:
            jobs += [pool.submit(compile_client, b) for b in backends]
        for j in jobs:
            j.result()
    find_server()
    define()
    with concurrent.futures.ThreadPoolExecutor(max(2, min(8, (os.cpu_count() or 2)))) as pool:
        futures = []
        for t in tests:
            if parts and not any(p in t[0] for p in parts):
                continue
            for b in backends:
                mine = t[:2] + (tuple(a[b] if isinstance(a, dict) else a for a in t[2]),) + t[3:]
                futures.append((pool.submit(one, mine, b), b))
        for f, b in futures:
            tell(f.result(), b)
    databases()
    if not parts:
        with concurrent.futures.ThreadPoolExecutor(2) as pool:
            for r, b in zip(pool.map(memory, backends), backends):
                tell(r, b)
finally:
    for p in children:
        p.kill()
    if keep:
        print("kept: " + TMP)
    else:
        shutil.rmtree(TMP, ignore_errors=True)
print("%d passed, %d failed, %d not run" % (results["PASS"], results["FAIL"], results["NOT RUN"]))
sys.exit(1 if results["FAIL"] or not results["PASS"] else 0)
