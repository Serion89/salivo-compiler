# TLS and HTTPS in the standard library

Every example on this page is compiled and run by `tests/docs/run.py`.

| Module | What it does |
| :--- | :--- |
| `salivo.std.http` | `httpsConnect`: HTTP/2 or HTTP/1.1 over TLS |
| `salivo.std.web` | `useTls`: a web server over HTTPS |
| `salivo.std.tls` | settings, and TLS for the streams of `salivo.std.runtime` |
| `salivo.std.tlsnet` | TLS for the blocking sockets of `salivo.std.net` |
| `salivo.std.dbtls` | `dbEnableTls`: TLS for the databases of `salivo.std.db` and `salivo.std.mongo` |

Clients work on every system, servers on Linux and Windows.

The protocol itself is the system's, so its security updates come with the system:

| System | Library | Versions |
| :--- | :--- | :--- |
| Linux | OpenSSL 3 (`libssl.so.3`), loaded at the first use | 1.2, 1.3 |
| Windows 11, Server 2022 and newer | SChannel | 1.2, 1.3 |
| Windows 10 from version 1809, Server 2019 | SChannel | 1.2 |
| macOS 10.14 and newer | Secure Transport | 1.2 |

## Load a page over HTTPS

```salivo
><salivo.std.core::{outln};
><salivo.std.runtime::{bufferNew, bufferText, bufferFree, runtimeCreate, runtimeStart, runtimeRun, runtimeShutdown, runtimeJoin, runtimeDestroy};
><salivo.std.http::{httpsConnect, request, sendRequest, finish, awaitResponse, status, protocolName, readAll, freeStream, httpClose};
><salivo.std.tls::{tlsClientConfig, tlsErrorName};

func load(x: int) -> int {
    let c = httpsConnect("example.com", 443, tlsClientConfig());
    if (!c.is_ok) { outln(tlsErrorName(c.error.kind) + ": " + c.error.message); return 1; }
    let s = request(c.value, "GET", "/").value;
    let _ = sendRequest(s, 0);
    let _ = finish(s);
    if (awaitResponse(s).is_ok) {
        let body = bufferNew(1000000).value;
        let n = readAll(s, body);
        outln(protocolName(s) + " " + str(status(s)));
        if (n.is_ok) { outln(bufferText(body, n.value)); }
        let _ = bufferFree(body);
    }
    let _ = freeStream(s);
    let _ = httpClose(c.value);
    return 0;
}

func main() -> int {
    let rt = runtimeCreate(0).value;
    let _ = runtimeStart(rt);
    let _ = runtimeRun(rt, load, 0);
    let _ = runtimeShutdown(rt);
    let _ = runtimeJoin(rt, 5000);
    let _ = runtimeDestroy(rt);
    return 0;
}
```

The server chooses between HTTP/2 and HTTP/1.1. Everything after `httpsConnect` is the same as with `httpConnect`.

## TLS on any stream

`tlsConnect` gives an ordinary `TcpStream`. `tcpRead`, `tcpWrite`, `tcpClose` and the rest work on it as before. One task may read while another one writes.

```salivo
><salivo.std.core::{outln};
><salivo.std.runtime::{bufferNew, bufferText, bufferFree, tcpRead, tcpWriteText, tcpClose, errorName, runtimeCreate, runtimeStart, runtimeRun, runtimeShutdown, runtimeJoin, runtimeDestroy};
><salivo.std.tls::{TlsVersion, tlsClientConfig, tlsMinVersion, tlsHandshakeTimeout, tlsConnect, tlsInfo, tlsReason, tlsErrorName};

func talk(x: int) -> int {
    let cfg = tlsClientConfig();
    let _ = tlsHandshakeTimeout(cfg, 3000);
    let s = tlsConnect("example.com", 443, cfg);
    if (!s.is_ok) { outln(tlsErrorName(s.error.kind) + ": " + s.error.message); return 1; }
    let i = tlsInfo(s.value).value;
    outln(i.version + " " + i.cipher);
    let _ = tcpWriteText(s.value, "GET / HTTP/1.0\r\nHost: example.com\r\n\r\n");
    let b = bufferNew(4096).value;
    let n = tcpRead(s.value, b, 4096);
    if (n.is_ok) { outln(bufferText(b, n.value)); } else { outln(errorName(n.error) + " " + tlsReason(s.value)); }
    let _ = bufferFree(b);
    let _ = tcpClose(s.value);
    return 0;
}

func main() -> int {
    let rt = runtimeCreate(0).value;
    let _ = runtimeStart(rt);
    let _ = runtimeRun(rt, talk, 0);
    let _ = runtimeShutdown(rt);
    let _ = runtimeJoin(rt, 5000);
    let _ = runtimeDestroy(rt);
    return 0;
}
```

For a protocol that starts without encryption (STARTTLS), connect with `tcpConnect`, say what the protocol wants, and then call `tlsClient(stream, host, cfg)`. After an error the stream is closed.

## A web server over HTTPS

`useTls` turns a server of `salivo.std.web` into one for HTTPS. Nothing else changes.

```salivo
><salivo.std.core::{outln};
><salivo.std.runtime::{runtimeCreate, runtimeStart, runtimeRun, runtimeShutdown, runtimeJoin, runtimeDestroy};
><salivo.std.tls::{tlsServerFiles, tlsErrorName};
><salivo.std.web::{WebCtx, webServer, useTls, configError, route, listen, shutdown, sendText};

func hello(ctx: WebCtx) -> int { return sendText(ctx, 200, "hello"); }

func serve(x: int) -> int {
    // the certificate of the server, then those that lead to the authority ("fullchain.pem")
    let cfg = tlsServerFiles("fullchain.pem", "privkey.pem");
    if (!cfg.is_ok) { outln(tlsErrorName(cfg.error.kind) + ": " + cfg.error.message); return 1; }
    let srv = webServer();
    let _ = route(srv, "GET", "/", hello);
    if (!useTls(srv, cfg.value).is_ok) { outln(configError(srv)); return 1; }
    if (!listen(srv, "0.0.0.0", 8443).is_ok) { outln("port 8443 is not free"); return 1; }
    // here the program waits for its end
    let _ = shutdown(srv);
    return 0;
}

func main() -> int {
    let rt = runtimeCreate(0).value;
    let _ = runtimeStart(rt);
    let _ = runtimeRun(rt, serve, 0);
    let _ = runtimeShutdown(rt);
    let _ = runtimeJoin(rt, 5000);
    let _ = runtimeDestroy(rt);
    return 0;
}
```

- **HTTP/2 or HTTP/1.1**, whichever the client prefers. `tlsAlpn` changes the names.
- **A new certificate:** call `useTls` again while the server runs. New connections get it, the others go on.
- **A client that speaks plain HTTP** gets no page: its connection is closed. Nothing is redirected by itself.
- **Each server has one certificate.** It can carry several names. Choosing one by the name that the client asks for (SNI) is not there.
- With `tlsRequireClientCert` only clients with a certificate get in. A handler cannot ask for that certificate yet.

## A server on any stream

```salivo
><salivo.std.core::{outln};
><salivo.std.runtime::{TcpStream, tcpListen, tcpAccept, tcpWriteText, tcpClose, listenerClose, spawn, release, runtimeCreate, runtimeStart, runtimeRun, runtimeShutdown, runtimeJoin, runtimeDestroy};
><salivo.std.tls::{TlsConfig, tlsServerFiles, tlsServer, tlsShutdown, tlsErrorName};

// one for all connections, set before the first one
let mut settings: TlsConfig = TlsConfig { address: 0 };

func answer(socket: int) -> int {
    let s = tlsServer(TcpStream { handle: socket }, settings);
    if (!s.is_ok) { outln(tlsErrorName(s.error.kind) + ": " + s.error.message); return 1; }
    let _ = tcpWriteText(s.value, "hello\n");
    let _ = tlsShutdown(s.value);
    let _ = tcpClose(s.value);
    return 0;
}

func serve(x: int) -> int {
    let cfg = tlsServerFiles("fullchain.pem", "privkey.pem");
    if (!cfg.is_ok) { outln(tlsErrorName(cfg.error.kind) + ": " + cfg.error.message); return 1; }
    settings = cfg.value;
    let l = tcpListen("0.0.0.0", 8443, 128);
    if (!l.is_ok) { return 1; }
    while (true) {
        let client = tcpAccept(l.value);
        if (!client.is_ok) { break; }
        // the handshake in the task of the connection: a slow client holds up nobody
        let t = spawn(answer, client.value.handle);
        if (t.is_ok) { let _ = release(t.value); }
    }
    let _ = listenerClose(l.value);
    return 0;
}

func main() -> int {
    let rt = runtimeCreate(0).value;
    let _ = runtimeStart(rt);
    let _ = runtimeRun(rt, serve, 0);
    let _ = runtimeShutdown(rt);
    let _ = runtimeJoin(rt, 5000);
    let _ = runtimeDestroy(rt);
    return 0;
}
```

- `tlsServerConfig(certificate, key)` takes the two PEM texts instead of files. The key may be PKCS #8, PKCS #1 or SEC 1, without a password.
- `tlsRequireClientCert(cfg, authorities)` refuses every client without a certificate of one of these authorities. `tlsInfo` gives the certificate (`peerCertificate`). Who may do what is for the program to decide.
- `tlsHandshakeTimeout` also ends clients that connect and say nothing (10 seconds unless you change it).
- Blocking sockets: `tlsNetServer(stream, cfg)` after `tcpaccept`.

## Without the async runtime

```salivo
><salivo.std.core::{outln};
><salivo.std.net::{tcpsendstr, tcprecvstr, shutdown};
><salivo.std.tls::{tlsClientConfig, tlsErrorName};
><salivo.std.tlsnet::{tlsNetConnect, tlsNetReason};

func main() -> int {
    let s = tlsNetConnect("example.com", 443, tlsClientConfig());
    if (!s.is_ok) { outln(tlsErrorName(s.error.kind) + ": " + s.error.message); return 0; }
    let _ = tcpsendstr(s.value, "GET / HTTP/1.0\r\nHost: example.com\r\n\r\n");
    while (true) {
        let part = tcprecvstr(s.value, 4096);
        if (!part.is_ok) { outln("broken off: " + tlsNetReason(s.value)); break; }
        if (part.value == "") { break; }
        outln(part.value);
    }
    let _ = shutdown(s.value);
    return 0;
}
```

## Databases

Call `dbEnableTls()` once at the start. After that the URL decides, for each pool:

```salivo
module main;
><salivo.std.db::{dbOpen, dbOpenError, poolOk, dbClose};
><salivo.std.dbtls::{dbEnableTls};

func main() -> int {
    dbEnableTls();
    let pool = dbOpen("postgres://app:secret@127.0.0.1:1/shop?sslmode=require&sslrootcert=/etc/shop/ca.pem", 4, 1000);
    if (!poolOk(pool)) {
        outln("no database: " + dbOpenError());
        return 0;
    }
    let _ = dbClose(pool);
    return 0;
}
```

| In a `postgres://` or `mysql://` URL | Meaning |
| :--- | :--- |
| no `sslmode`, or `sslmode=disable` | not encrypted |
| `sslmode=require`, `verify-ca`, `verify-full` | encrypted, and the certificate is checked in full. **PostgreSQL's own tools check nothing with `require`**, so a URL from there may need `sslrootcert` here |
| `sslrootcert=FILE` | trust the certificates in this PEM file instead of the system's |
| `sslmode=unsafe-skip-verify` | encrypted, but anybody can answer |
| `sslmode=prefer`, `allow` | an error: they can go on without encryption and say nothing |
| any other option | an error |

| In a `mongodb://` URL | Meaning |
| :--- | :--- |
| `tls=true` (or `ssl=true`) | encrypted, and the certificate is checked in full |
| `tlsCAFile=FILE` | trust the certificates in this PEM file instead of the system's |
| `tlsInsecure=true` | encrypted, but anybody can answer |
| any other option that begins with `tls` or `ssl` | an error. Other options are passed over, as before |

- An error in the URL is found before a connection is opened. Write special characters in a file name as `%XX`.
- A server without TLS is an error. Name and password are never sent to it.
- Without `dbEnableTls()`, a URL that asks for TLS is an error that says so. A program that does not call it contains no TLS, and Kiln goes on linking it statically on Linux.
- The request that stops a query is encrypted as well.
- Client certificates, `mongodb+srv` and SCRAM with channel binding are not supported.

## Settings

```salivo
><salivo.std.core::{outln};
><salivo.std.collections::{vecNew, push};
><salivo.std.tls::{TlsVersion, tlsClientConfig, tlsCheck, tlsTrustFile, tlsMinVersion, tlsAlpn, tlsErrorName};

func main() -> int {
    let cfg = tlsClientConfig();
    // a private authority: now only its certificates count, those of the system do not
    let t = tlsTrustFile(cfg, "company-ca.pem");
    if (!t.is_ok) { outln(t.error.message); }
    let _ = tlsMinVersion(cfg, TlsVersion::Tls13);
    let _ = tlsAlpn(cfg, push<string>(push<string>(vecNew<string>(), "h2"), "http/1.1"));
    // tells before the first connection whether the settings can work
    let c = tlsCheck(cfg);
    if (!c.is_ok) { outln(tlsErrorName(c.error.kind) + ": " + c.error.message); }
    return 0;
}
```

- One `TlsConfig` serves any number of connections, also from several threads. Make it once. Complete it before the first connection; a later change is an error.
- After a list of certificates that could not be read, no connection can be made with these settings. They do not fall back to the system's list.
- `tlsClientCert(cfg, certificate, key)` shows a certificate to the server. Linux and Windows.
- **`tlsUnsafeSkipVerification` turns off every check.** Then anybody between the two sides can read and change everything. Use it in tests only. For a private authority use `tlsTrustFile`.

## What is checked

Before a single byte of the program is sent, and with no way around it but `tlsUnsafeSkipVerification`:

| What is wrong | Error |
| :--- | :--- |
| expired, or not valid yet | `CertificateExpired` |
| no chain to a trusted authority, self-signed, damaged, not meant for a server | `CertificateUntrusted` |
| for other hosts | `HostnameMismatch` |
| no common version or cipher, no TLS at the other side, a refusal, a broken connection | `HandshakeFailed` |
| no end of the handshake within 10 seconds (`tlsHandshakeTimeout`) | `Timeout` |
| no OpenSSL 3, or a system that is too old | `Unavailable` |

- The name of the host has to stand among the names of the certificate (SAN). The subject does not count. `*.example.com` stands for exactly one label.
- An error never leads to an unencrypted connection.
- **The end:** when the connection ends without the closing message of TLS, `tcpRead` gives `Truncated` and not `Eof`, because somebody may have cut it. `tlsReason` has the sentence. The blocking sockets give an error.

## Limits

- **A server that leaves out a middle certificate** is refused (`CertificateUntrusted`). It is never loaded from the address that stands in the server's certificate. Windows may still accept such a server when it knows the middle certificate from somewhere else.
- **Windows may load a root certificate from Microsoft** when it is needed for the first time. That counts into the time for the handshake and blocks no other task of the runtime.
- **The reason of a refusal can get lost on Windows.** In TLS 1.3 a server refuses a client without a certificate only after the client may send. When it then closes while data is under way, Windows throws the reason away: `tcpRead` gives `ConnectionReset` and `tlsReason` is empty.
- **Revoked certificates** are not noticed. No system is asked to look them up, because that needs connections to other servers and fails often.
- **macOS:** TLS 1.2 only. A server that accepts only TLS 1.3 cannot be reached, and the error says so. Apple offers TLS 1.3 only in a library that wants to own the connection.
- **`tlsShutdown` on macOS** works only after the other side has ended. Before that it gives `Unsupported` (`tcpShutdown` too) and changes nothing: Apple's library stops reading at that moment, so data that is still on its way would be lost. Read to the end first, or close the stream.
- **macOS has no servers and no client certificates yet** (`Unsupported`).
- **Private keys on Windows:** Windows uses a key only from its own key store. So `tlsServerConfig` and `tlsClientCert` put it there under a random name, encrypted for this user and readable only by this user and the system. It is deleted with the settings, at the end of the program, and at Ctrl+C. When a program is killed, the next one that loads a key deletes it. Keys of running programs are never touched. A program that catches Ctrl+C itself and goes on cannot take new connections after it.
- **Certificates in between on Windows:** Windows sends them only from its own certificate store. When one is missing there, `tlsServerConfig` gives `Unsupported` and names the command that adds it (`certutil -user -addstore CA FILE`). Nothing is added by itself.
- **Kinds of keys on Windows:** RSA and EC with P-256, P-384 and P-521. OpenSSL on Linux also takes Ed25519.
- **No name in common (ALPN):** the connection goes on without one. A web server then speaks HTTP/1.1 or HTTP/2, whichever the client begins with.
- **Static programs on Linux:** OpenSSL is loaded while the program runs, so a program with TLS is linked dynamically and needs `clang` to build. Without `clang`, and for the certified and static builds, the compiler stops with a message (BE024). It never builds a program whose TLS cannot work.
- **Not there:** session resumption, 0-RTT, pre-shared keys, client certificates from a key store, several certificates on one server (SNI), OCSP stapling, renegotiation (refused; TLS 1.3 key updates work).
- **The time for the handshake** covers the whole handshake on the async streams. On the blocking sockets it limits each wait in it. Neither includes finding the address and connecting.
- **wasm32** has no TLS.

## Tests

`python3 tests/tls/run.py --comp=COMPILER` starts servers that behave well and badly, about 140 cases on each back end, among them servers that speak as much PostgreSQL, MySQL and MongoDB as the drivers need. It needs Python 3.8 and the `openssl` command, and runs on Linux, Windows and macOS. What cannot run on a system is listed as `NOT RUN`.

`python3 tests/tls/server.py --comp=COMPILER` does the same for servers, with clients of Python, `openssl` and `curl`: about 55 cases on each back end. On Windows it also checks the key store: who may read a key, and that the keys of killed programs go and those of running ones stay.
