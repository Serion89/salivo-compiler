#!/usr/bin/env python3
"""TLS servers and HTTPS of std.web (salivo.std.tls, tlsnet, web) against clients that behave well and badly.

    python3 tests/tls/server.py --comp=PATH [--backend=llvm|kiln|both] [name part ...]

Needs what tests/tls/run.py needs, whose certificates it uses. Clients: Python's ssl module, openssl s_client, curl where they are
there. --run=CMD, --tree=DIR as in run.py; --programs=DIR takes server.exe and web.exe from there; --rsa: every key is RSA.
On Windows it puts the certificate "Salivo Test Middle" into the store of this user for one case and takes it out again.
"""
import os
import random
import select
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
programs_dir = next((os.path.abspath(a[11:]) for a in sys.argv[1:] if a.startswith("--programs=")), "")
rsa = "--rsa" in sys.argv
sys.argv = [a for a in sys.argv if not a.startswith("--programs=") and a != "--rsa"]
# the helpers of run.py, without its tests
text = open(os.path.join(HERE, "run.py"), encoding="utf-8").read()
exec(compile(text[:text.index("# ---- the tests run here")].replace("__file__", repr(os.path.join(HERE, "run.py"))), "run.py", "exec"))

if rsa:
    issue_any = issue

    def issue(*a, **kw):
        issue_any(*a, **dict(kw, kind="rsa"))


class WindowsKeys:
    """The key store of this user: the names that begin with SalivoTls., and who may read a key"""
    def __init__(self):
        import ctypes
        from ctypes import wintypes
        self.c, self.n, self.a = ctypes, ctypes.WinDLL("ncrypt"), ctypes.WinDLL("advapi32")
        self.wide = ctypes.c_wchar_p
        handle = ctypes.c_size_t
        for f, args in [("NCryptOpenStorageProvider", [ctypes.POINTER(handle), self.wide, wintypes.DWORD]),
                        ("NCryptEnumKeys", [handle, self.wide, ctypes.POINTER(ctypes.c_void_p), ctypes.POINTER(ctypes.c_void_p), wintypes.DWORD]),
                        ("NCryptOpenKey", [handle, ctypes.POINTER(handle), self.wide, wintypes.DWORD, wintypes.DWORD]),
                        ("NCryptGetProperty", [handle, self.wide, ctypes.c_void_p, wintypes.DWORD, ctypes.POINTER(wintypes.DWORD), wintypes.DWORD]),
                        ("NCryptFreeBuffer", [ctypes.c_void_p]), ("NCryptFreeObject", [handle])]:
            getattr(self.n, f).argtypes, getattr(self.n, f).restype = args, ctypes.c_ulong
        self.store = handle()
        assert self.n.NCryptOpenStorageProvider(ctypes.byref(self.store), "Microsoft Software Key Storage Provider", 0) == 0

    def names(self):
        out, k, at = set(), self.c.c_void_p(), self.c.c_void_p()
        while self.n.NCryptEnumKeys(self.store, None, self.c.byref(k), self.c.byref(at), 0x40) == 0:
            name = self.c.cast(k, self.c.POINTER(self.wide))[0]
            if name.startswith("SalivoTls."):
                out.add(name)
            self.n.NCryptFreeBuffer(k)
        self.n.NCryptFreeBuffer(at)
        return out

    def rights(self, name):
        key, size, text = self.c.c_size_t(), self.c.c_ulong(), self.wide()
        assert self.n.NCryptOpenKey(self.store, self.c.byref(key), name, 0, 0x40) == 0
        room = self.c.create_string_buffer(4096)
        r = self.n.NCryptGetProperty(key, "Security Descr", room, 4096, self.c.byref(size), 4 | 0x40)
        self.n.NCryptFreeObject(key)
        assert r == 0, "no rights to read: 0x%08x" % r
        assert self.a.ConvertSecurityDescriptorToStringSecurityDescriptorW(room, 1, 4, self.c.byref(text), None)
        return text.value


def compile_program(name, b):
    exe = path("%s_%s.exe" % (name, b))
    if programs_dir:
        return os.path.join(programs_dir, name + ".exe")
    src = path("%s_%s.sal" % (name, b))
    shutil.copy(os.path.join(HERE, name + ".sal"), src)
    env = dict(os.environ, SALIVO_BACKEND=b, SALIVO_RUNTIME_TEST="1", SALIVO_SOURCE_FILE=src, SALIVO_BOOTSTRAP_OUTPUT=exe,
               SALIVO_STAGE3_DIR=os.path.join(tree, "compiler", "stage3"), SALIVO_STD_DIR=os.path.join(tree, "std"))
    c = subprocess.run([comp], env=env, capture_output=True, text=True, errors="replace")
    if not os.path.exists(exe):
        sys.exit((c.stdout + c.stderr)[-3000:] + "\n%s.sal does not compile [%s]" % (name, b))
    return exe


class Server:
    """A program that prints "port N" and is ended by stop(), which gives what it printed after that"""
    def __init__(self, exe, *args):
        self.p = subprocess.Popen(before + [exe] + [str(a) for a in args], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace", cwd=TMP)
        self.lines = []
        self.port = 0
        self.first = []
        for line in self.p.stdout:
            if line.startswith("port "):
                self.port = int(line[5:])
                break
            self.first.append(line.strip())
        self.reader = threading.Thread(target=lambda: self.lines.extend(x.strip() for x in self.p.stdout), daemon=True)
        self.reader.start()

    def said(self, pattern, wait=5):
        end = time.time() + wait
        while time.time() < end:
            if any(re.search(pattern, x) for x in self.lines):
                return True
            time.sleep(0.01)
        return False

    def stop(self, ask):
        try:
            ask()
        except OSError:
            pass
        try:
            self.p.wait(20)
        except subprocess.TimeoutExpired:
            self.p.kill()
            return ["does not end"]
        self.reader.join(5)
        return self.lines


def client(port, ca="ca", cert=None, low=None, high=None, alpn=None, name="localhost", ciphers=None):
    x = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    warnings.simplefilter("ignore", DeprecationWarning)
    if ciphers:
        x.set_ciphers(ciphers)
    x.load_verify_locations(path(ca + ".pem"))
    if cert:
        x.load_cert_chain(path(cert + ".pem"), path(cert + ".key"))
    if low:
        x.minimum_version = low
    if high:
        x.maximum_version = high
    if alpn:
        x.set_alpn_protocols(alpn)
    return x.wrap_socket(socket.create_connection(("127.0.0.1", port), 20), server_hostname=name)


def drain(t):
    out = b""
    while True:
        d = t.recv(1 << 16)
        if not d:
            return out
        out += d


def ask(port, line, more=b"", **kw):
    with client(port, **kw) as t:
        t.sendall(line.encode() + b"\n" + more)
        return drain(t)


def text16(n):
    return (b"0123456789abcdef" * (n // 16 + 1))[:n]


def raw(port, data, wait=5.0):
    """What the server answers to bytes that are no TLS, until it closes"""
    with socket.create_connection(("127.0.0.1", port), 20) as c:
        c.settimeout(wait)
        c.sendall(data)
        out = b""
        try:
            while True:
                d = c.recv(4096)
                if not d:
                    return out
                out += d
        except ConnectionError:
            return out


v12, v13 = ssl.TLSVersion.TLSv1_2, ssl.TLSVersion.TLSv1_3
server13 = system == "linux" or (system == "windows" and sys.platform == "win32" and sys.getwindowsversion().build >= 20348)


class Cases:
    def __init__(self, backend, exe, web):
        self.b, self.exe, self.web_exe = backend, exe, web

    def case(self, name, f, when=True, why=""):
        if parts and not any(p in name for p in parts):
            return
        if not when:
            tell(("NOT RUN", name, why), self.b)
            return
        try:
            bad = f()
        except (OSError, ValueError, AssertionError, subprocess.SubprocessError) as e:
            bad = "%s: %s" % (type(e).__name__, e)
        tell(("FAIL", name, str(bad)) if bad else ("PASS", name, ""), self.b)

    def server(self, what, *more, cert="good"):
        if what == "net":
            with socket.socket() as s:
                s.bind(("127.0.0.1", 0))
                more = more + ("port=%d" % s.getsockname()[1],)
        return Server(self.exe, what, path(cert + ".pem"), path(cert + ".key"), *more)

    def basic(self, what):
        s = self.server(what, "ms=3000")
        p = s.port

        def info(expect, **kw):
            got = ask(p, "info", **kw).decode()
            return "" if re.match(expect, got) else "expected %s, got %r" % (expect, got)
        n = " (%s)" % what
        self.case("TLS 1.2" + n, lambda: info(r"TLSv1\.2 \[\] 0 TLS_|TLSv1\.2 \[\] 0 ECDHE", high=v12))
        self.case("TLS 1.3" + n, lambda: info(r"TLSv1\.3 \[\] 0 TLS_", low=v13), when=server13 and has13, why="the two sides have no TLS 1.3 together here")
        self.case("3 MB from the server" + n, lambda: "" if ask(p, "send 3000000") == text16(3000000) else "the data is different")
        big = bytes(random.choices(range(33, 127), k=1 << 20))  # the blocking sockets of the server take texts

        def echo():
            # one thread for both directions: Python's ssl crashes when two use one connection
            with client(p) as t:
                t.sendall(b"echo %d\n" % len(big))
                t.setblocking(False)
                got, sent, end = [], 0, time.time() + 20
                while time.time() < end:
                    moved = False
                    try:
                        if sent < len(big):
                            sent += t.send(big[sent:sent + 16384])
                            moved = True
                    except (ssl.SSLWantReadError, ssl.SSLWantWriteError):
                        pass
                    try:
                        d = t.recv(1 << 16)
                        if not d:
                            break
                        got.append(d)
                        moved = True
                    except (ssl.SSLWantReadError, ssl.SSLWantWriteError):
                        pass
                    if not moved:
                        select.select([t], [t] if sent < len(big) else [], [], 0.05)
                return "" if b"".join(got) == big else "the echo is different"
        self.case("1 MB there and back" + n, echo)
        self.case("a client that wants another host" + n, lambda: refuses(lambda: client(p, name="other.example"), "CERTIFICATE_VERIFY_FAILED"))
        self.case("HTTP without TLS" + n, lambda: "" if b"HTTP" not in raw(p, b"GET / HTTP/1.1\r\nHost: x\r\n\r\n") and s.said("^refused HandshakeFailed") else s.lines)
        self.case("TLS 1.1" + n, lambda: refuses(lambda: client(p, low=ssl.TLSVersion.TLSv1_1, high=ssl.TLSVersion.TLSv1_1, ciphers="DEFAULT@SECLEVEL=0"), "PROTOCOL_VERSION|UNSUPPORTED|closed|reset|EOF|NO_PROTOCOLS"))
        hello = first_bytes()

        def cut(k):
            with socket.create_connection(("127.0.0.1", p), 20) as c:
                c.sendall(hello[:k])
                c.shutdown(socket.SHUT_WR)
                c.settimeout(5)
                while c.recv(4096):
                    pass
            return ""
        self.case("a ClientHello that is cut off" + n, lambda: cut(1) or cut(5) or cut(100) or cut(len(hello)))
        self.case("random bytes" + n, lambda: [raw(p, b"\x16\x03\x01" + os.urandom(600)) for _ in range(5)] and "")
        self.case("still there after all that" + n, lambda: "" if ask(p, "send 10") == text16(10) else "no")
        out = s.stop(lambda: ask(p, "quit"))
        self.case("ends well" + n, lambda: "" if out and out[-1] == "end" else out[-5:])

    def settings(self):
        s = self.server("task", "ms=400")
        p = s.port

        def silent():
            with socket.create_connection(("127.0.0.1", p), 20) as c:
                begin = time.time()
                good = ask(p, "send 5") == text16(5)
                c.settimeout(5)
                try:
                    over = c.recv(1) == b""
                except ConnectionError:
                    over = True
                took = time.time() - begin
            return "" if good and over and took < 3 and s.said("^refused Timeout") else "%s %s %.1f %s" % (good, over, took, s.lines)
        self.case("a client that says nothing", silent)

        def many():
            with concurrent.futures.ThreadPoolExecutor(30) as pool:
                got = list(pool.map(lambda i: ask(p, "send %d" % (i * 37)) == text16(i * 37), range(300)))
            return "" if all(got) else "%d wrong" % got.count(False)
        slow = self.server("task")
        p = slow.port
        self.case("300 clients, 30 at a time", many)

        def leaves():
            t = client(p)
            t.sendall(b"echo 100000\nabc")
            t.recv(3)
            t.close()
            return "" if slow.said(r"^read 3 ") else slow.lines
        self.case("a client that leaves in the middle", leaves)

        def memory():
            def rss():
                with open("/proc/%d/status" % slow.p.pid) as f:
                    return int(re.search(r"VmRSS:\s+(\d+)", f.read())[1])
            # TLS 1.2: with 1.3 the allocator itself needs thousands of clients until it has enough
            for _ in range(200):
                ask(p, "send 100", high=v12)
            grown = 0
            for _ in range(3):  # a leak grows each time, the allocator finds its size
                a = rss()
                for _ in range(800):
                    ask(p, "send 100", high=v12)
                grown = rss() - a
                if grown < 300:
                    return ""
            return "%d KB more, three times" % grown
        self.case("memory of 800 clients", memory, when=sys.platform == "linux" and not before, why="only on Linux")
        slow.stop(lambda: ask(slow.port, "quit"))
        s.stop(lambda: ask(s.port, "quit"))
        s = self.server("task", "alpn=abc")
        p = s.port
        self.case("ALPN", lambda: "" if b"[abc]" in ask(p, "info", alpn=["x", "abc"]) else "no")
        self.case("ALPN, nothing in common", lambda: "" if b"[]" in ask(p, "info", alpn=["x"]) else "no")
        s.stop(lambda: ask(p, "quit"))
        s = self.server("task", "min=13")
        p = s.port
        self.case("TLS 1.3 only", lambda: refuses(lambda: client(p, high=v12), "PROTOCOL_VERSION|closed|reset|EOF") or ("" if b"TLSv1.3" in ask(p, "info") else "no"),
                  when=server13 and has13, why="the two sides have no TLS 1.3 together here")
        s.stop(lambda: ask(p, "quit"))

        def between():
            s = self.server("task", cert="chainfull")
            if system == "windows":
                if not any(x.startswith("no settings Unsupported") and "Salivo Test Middle" in x and "certutil" in x for x in s.first):
                    s.p.kill()
                    return "Windows does not have it, and that is not said: %s" % s.first
                subprocess.run(["certutil", "-user", "-addstore", "CA", path("middle.pem")], check=True, capture_output=True)
                s = self.server("task", cert="chainfull")
            good = s.port and ask(s.port, "send 3") == b"012"
            s.stop(lambda: ask(s.port, "quit"))
            return "" if good else "no: %s" % s.first

        def with_store():
            try:
                return between()
            finally:
                if system == "windows":
                    subprocess.run(["certutil", "-user", "-delstore", "CA", "Salivo Test Middle"], capture_output=True)
        self.case("the certificates in between are sent", with_store, when=system != "windows" or sys.platform == "win32", why="only on a real Windows")
        out = subprocess.run(before + [self.exe, "misuse", path("good.pem"), path("good.key"), "other=" + path("other.key")], capture_output=True, text=True, timeout=60).stdout
        want = ["no certificate", "no key", "the key of another", "damaged", "no file", "a client asks", "a second identity", "settings of a client", "settings of a server"]
        self.case("settings that cannot work", lambda: "" if out.split("\n") == [w + " InvalidArgument" for w in want] + ["end", ""] else out)

    def keys(self):
        """Windows keeps the key in the store of the user while the program runs"""
        k = WindowsKeys()
        before_all = k.names()
        a = self.server("task")
        mine = k.names() - before_all
        self.case("the key is stored under a name of its own", lambda: "" if len(mine) == 1 else mine)

        def rights():
            who = re.findall(r"\(([^)]*)\)", k.rights(min(mine)))
            others = [x for x in who if not re.search(r";(SY|S-1-5-21-[-0-9]+|S-1-12-1-[-0-9]+|LA)$", x)]
            return "" if len(who) == 2 and not others else who
        self.case("only this user and the system may read it", rights)
        b = self.server("task")
        both = k.names() - before_all
        self.case("a second program leaves the key of the first alone", lambda: "" if mine < both and len(both) == 2 and ask(a.port, "send 1") == b"0" else both)
        b.p.kill()
        b.p.wait()
        self.case("a killed program leaves its key", lambda: "" if k.names() - before_all == both else k.names())
        c = self.server("task")
        now = k.names() - before_all
        self.case("the next program deletes it, and only it", lambda: "" if mine < now and len(now) == 2 and not (both - mine) & now and ask(a.port, "send 1") == b"0" else (mine, both, now))
        c.stop(lambda: ask(c.port, "quit"))
        a.stop(lambda: ask(a.port, "quit"))
        self.case("no key is left at the end", lambda: "" if not (k.names() & (mine | both | now)) else k.names())

    def clients(self, what):
        if system == "windows" and sys.platform != "win32":
            self.case("certificates of clients (%s)" % what, None, when=False, why="Wine does not ask for them")
            return
        s = self.server(what, "ca=" + path("ca.pem"))
        p = s.port
        n = " (%s)" % what
        self.case("a client with a certificate" + n, lambda: "" if re.match(rb"\S+ \[\] [1-9]\d\d+ ", ask(p, "info", cert="user")) else "no")
        for name, cert, kind in [("without one", None, "HandshakeFailed|CertificateUntrusted"), ("of another authority", "stranger", "CertificateUntrusted"), ("that has expired", "userold", "CertificateExpired")]:
            for v, when in [(v12, True), (v13, server13 and has13)]:
                def no_answer():
                    # in TLS 1.3 the client is done before the server has looked at its certificate: then it sees only the end
                    if not ask(p, "info", cert=cert, low=v, high=v):
                        raise OSError("no answer")

                def f():
                    seen = len(s.lines)
                    r = refuses(no_answer, ".")
                    if r:
                        return r
                    end = time.time() + 5
                    while time.time() < end and len(s.lines) == seen:
                        time.sleep(0.01)
                    return "" if any(re.match("refused (%s)" % kind, x) for x in s.lines[seen:]) else s.lines[seen:]
                self.case("a client %s, %s%s" % (name, "1.2" if v == v12 else "1.3", n), f, when=when, why="the two sides have no TLS 1.3 together here")
        s.stop(lambda: ask(p, "quit", cert="user"))

    def web(self):
        # a second certificate of the same authority: with one in between, Windows would need that in its store
        second = "chainfull" if system != "windows" else "rsa"
        s = Server(self.web_exe, path("good.pem"), path("good.key"), path(second + ".pem"), path(second + ".key"))
        p = s.port
        self.case("std.web: settings of a client", lambda: "" if "tlsServerConfig" in " ".join(s.first) else s.first)

        def get(url, **kw):
            with client(p, **kw) as t:
                t.sendall(("GET %s HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n" % url).encode())
                head, _, body = drain(t).partition(b"\r\n\r\n")
                return head, body
        self.case("std.web: HTTP/1.1", lambda: "" if get("/hello")[1] == b"https HTTP/1.1" else get("/hello"))
        self.case("std.web: 2 MB", lambda: "" if get("/send/2000000")[1] == text16(2000000) else "the page is different")

        def keep():
            with client(p) as t:
                f = t.makefile("rb")
                for i in range(5):
                    t.sendall(b"GET /send/%d HTTP/1.1\r\nHost: localhost\r\n\r\n" % (i + 1))
                    while f.readline().strip():
                        pass
                    if f.read(i + 1) != text16(i + 1):
                        return "answer %d is different" % i
            return ""
        self.case("std.web: five requests on one connection", keep)
        curl = shutil.which("curl")

        def h2(url, *more):
            return subprocess.run([curl, "-sS", "--http2", "--cacert", path("ca.pem"), "--resolve", "localhost:%d:127.0.0.1" % p, *more, "https://localhost:%d%s" % (p, url)],
                                  capture_output=True, timeout=30)
        has2 = bool(curl) and b"HTTP2" in subprocess.run([curl, "--version"], capture_output=True).stdout
        self.case("std.web: HTTP/2", lambda: "" if h2("/hello").stdout == b"https HTTP/2" else h2("/hello"), when=has2, why="there is no curl with HTTP/2")
        self.case("std.web: HTTP/2, 2 MB", lambda: "" if h2("/send/2000000").stdout == text16(2000000) else "the page is different", when=has2, why="there is no curl with HTTP/2")

        def many():
            with concurrent.futures.ThreadPoolExecutor(20) as pool:
                got = list(pool.map(lambda i: get("/send/%d" % (i * 100))[1] == text16(i * 100), range(200)))
            return "" if all(got) else "%d wrong" % got.count(False)
        self.case("std.web: 200 clients, 20 at a time", many)
        self.case("std.web: HTTP without TLS", lambda: "" if b"HTTP/1.1 200" not in raw(p, b"GET /hello HTTP/1.1\r\nHost: x\r\n\r\n") else "it answers in plain text")

        def serial():
            with client(p) as t:
                return t.getpeercert()["serialNumber"]

        def renew():
            old = client(p)
            a = serial()
            if get("/renew")[1] != b"renewed":
                return "not renewed"
            old.sendall(b"GET /send/4 HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            goes_on = drain(old).endswith(b"0123")
            old.close()
            return "" if serial() != a and goes_on else "%s %s" % (serial() != a, goes_on)
        self.case("std.web: a new certificate while it runs", renew)

        def servers():
            def rss():
                with open("/proc/%d/status" % s.p.pid) as f:
                    return int(re.search(r"VmRSS:\s+(\d+)", f.read())[1])
            get("/servers")
            a = rss()
            for _ in range(5):
                if get("/servers")[1] != b"done":
                    return "no servers"
            return "" if rss() - a < 1200 else "%d KB more after 1000 servers" % (rss() - a)
        self.case("std.web: servers that end let go of the certificate", servers, when=sys.platform == "linux" and not before, why="only on Linux")
        out = s.stop(lambda: get("/quit"))
        self.case("std.web: ends well", lambda: "" if out == ["end"] else out[-5:])

    def all(self):
        if system == "mac":
            s = self.server("task")
            s.p.kill()
            self.case("no server on macOS", lambda: "" if any(x.startswith("no settings Unsupported") for x in s.first) else s.first)
            return
        self.basic("task")
        self.basic("net")
        self.settings()
        self.clients("task")
        self.clients("net")
        self.web()
        if system == "windows" and sys.platform == "win32":
            self.keys()


def refuses(f, why):
    """Whether f fails, and with a reason like why"""
    try:
        f()
    except (OSError, ValueError) as e:
        return "" if re.search(why, str(e) + type(e).__name__, re.I) else "refused, but: %s %s" % (type(e).__name__, e)
    return "it is accepted"


def first_bytes():
    """A ClientHello"""
    i, o = ssl.MemoryBIO(), ssl.MemoryBIO()
    t = ssl.create_default_context().wrap_bio(i, o, server_hostname="localhost")
    try:
        t.do_handshake()
    except ssl.SSLWantReadError:
        pass
    return o.read()


try:
    make_certificates()
    if programs_dir:
        backends = ["given"]
    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        made = {(n, b): pool.submit(compile_program, n, b) for n in ("server", "web") for b in backends}
        made = {k: f.result() for k, f in made.items()}
    # on Windows one back end after the other, for the cases about the key store
    with concurrent.futures.ThreadPoolExecutor(1 if system == "windows" else 2) as pool:
        for f in [pool.submit(Cases(b, made["server", b], made["web", b]).all) for b in backends]:
            f.result()
finally:
    shutil.rmtree(TMP, ignore_errors=True)
print("%d passed, %d failed, %d not run" % (results["PASS"], results["FAIL"], results["NOT RUN"]))
sys.exit(1 if results["FAIL"] or not results["PASS"] else 0)
