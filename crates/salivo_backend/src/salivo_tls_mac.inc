/* SPDX-License-Identifier: FSL-1.1-ALv2 */
/* TLS on macOS: Secure Transport, which is part of the system. TLS 1.2 as a client; the system has TLS 1.3 only in
 * Network.framework, which wants to own the socket. The frameworks are loaded with dlopen at the first use, so a program without
 * TLS does not load them and the linker needs no framework. The declarations stand here because cross-compiling has no headers
 * of Apple's; they are those of SecureTransport.h, SecTrust.h, SecCertificate.h and CoreFoundation.
 * The certificate is checked by SecTrust, before a single byte of the program is sent.
 * Included by salivo_task_runtime.c after salivo_tls.inc. */

#ifndef STLS_MAC_SECURITY
#define STLS_MAC_SECURITY "/System/Library/Frameworks/Security.framework/Security"
#define STLS_MAC_CF "/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation"
#endif

typedef int (*StlsMacIo)(const void* connection, void* data, size_t* len);

#define STLS_MAC(X) \
    X(void*, SSLCreateContext, (const void*, int, int)) X(int, SSLSetIOFuncs, (void*, StlsMacIo, StlsMacIo)) X(int, SSLSetConnection, (void*, const void*)) \
    X(int, SSLSetPeerDomainName, (void*, const char*, size_t)) X(int, SSLSetProtocolVersionMin, (void*, int)) \
    X(int, SSLSetSessionOption, (void*, int, unsigned char)) X(int, SSLHandshake, (void*)) X(int, SSLCopyPeerTrust, (void*, void**)) \
    X(int, SSLRead, (void*, void*, size_t, size_t*)) X(int, SSLWrite, (void*, const void*, size_t, size_t*)) X(int, SSLClose, (void*)) \
    X(int, SSLGetNegotiatedProtocolVersion, (void*, int*)) X(int, SSLGetNegotiatedCipher, (void*, void*)) \
    X(int, SSLSetALPNProtocols, (void*, const void*)) X(int, SSLCopyALPNProtocols, (void*, const void**)) \
    X(void*, SecPolicyCreateSSL, (unsigned char, const void*)) X(int, SecTrustSetPolicies, (void*, const void*)) \
    X(int, SecTrustSetAnchorCertificates, (void*, const void*)) X(int, SecTrustSetAnchorCertificatesOnly, (void*, unsigned char)) \
    X(int, SecTrustSetNetworkFetchAllowed, (void*, unsigned char)) X(unsigned char, SecTrustEvaluateWithError, (void*, void**)) \
    X(void*, SecTrustGetCertificateAtIndex, (void*, long)) X(void*, SecCertificateCreateWithData, (const void*, const void*)) \
    X(const void*, SecCertificateCopyData, (const void*))
#define STLS_CF(X) \
    X(void, CFRelease, (const void*)) X(const void*, CFDataCreate, (const void*, const unsigned char*, long)) X(long, CFDataGetLength, (const void*)) \
    X(const unsigned char*, CFDataGetBytePtr, (const void*)) X(const void*, CFStringCreateWithCString, (const void*, const char*, unsigned)) \
    X(unsigned char, CFStringGetCString, (const void*, char*, long, unsigned)) X(void*, CFArrayCreateMutable, (const void*, long, const void*)) \
    X(void, CFArrayAppendValue, (void*, const void*)) X(long, CFArrayGetCount, (const void*)) X(const void*, CFArrayGetValueAtIndex, (const void*, long)) \
    X(long, CFErrorGetCode, (void*)) X(const void*, CFErrorCopyDescription, (void*))

static struct {
#define X(r, name, args) r (*name) args;
    STLS_MAC(X)
    STLS_CF(X)
#undef X
    const void* array_calls; /* kCFTypeArrayCallBacks */
} stls_m;

#define X(r, name, args) #name "\0"
static const char stls_names_security[] = STLS_MAC(X);
static const char stls_names_cf[] = STLS_CF(X) "kCFTypeArrayCallBacks\0";
#undef X

#define STLS_UTF8 0x08000100u
/* results of Secure Transport */
#define STLS_ERR_WOULD_BLOCK (-9803)
#define STLS_ERR_CLOSED (-9805)
#define STLS_ERR_AUTH_STOP (-9841) /* the handshake stands still for our check of the certificate */

static pthread_once_t stls_once = PTHREAD_ONCE_INIT;
static int stls_loaded;
static char stls_load_text[400];

static void stls_load(void) {
    void* sec = dlopen(STLS_MAC_SECURITY, RTLD_NOW | RTLD_LOCAL);
    void* cf = dlopen(STLS_MAC_CF, RTLD_NOW | RTLD_LOCAL);
    const char* missing = sec && cf ? 0 : "Security.framework";
    if (!missing) missing = stls_bind(sec, stls_names_security, (void**)&stls_m);
    if (!missing) missing = stls_bind(cf, stls_names_cf, (void**)&stls_m.CFRelease); /* the first of the second library */
    if (missing) {
        stls_say(stls_load_text, "TLS needs macOS 10.14 or a newer one: the system has no ", missing, 0);
        return;
    }
    stls_loaded = 1;
}

typedef struct { unsigned char* p; int at, n, cap; } StlsBytes; /* the bytes from at to n wait */

static int stls_put(StlsBytes* b, const void* p, int n) {
    if (b->at == b->n) b->at = b->n = 0;
    if (b->cap - b->n < n && b->at > 0) {
        memmove(b->p, b->p + b->at, (size_t)(b->n - b->at));
        b->n -= b->at;
        b->at = 0;
    }
    if (b->cap - b->n < n) {
        int cap = b->cap ? b->cap : 4096;
        while (cap - b->n < n) {
            if (cap > (1 << 29)) return 0;
            cap *= 2;
        }
        unsigned char* q = (unsigned char*)realloc(b->p, (size_t)cap);
        if (!q) return 0;
        b->p = q;
        b->cap = cap;
    }
    memcpy(b->p + b->n, p, (size_t)n);
    b->n += n;
    return 1;
}

static int stls_get(StlsBytes* b, void* p, int cap) {
    int n = b->n - b->at < cap ? b->n - b->at : cap;
    if (n > 0) memcpy(p, b->p + b->at, (size_t)n);
    b->at += n;
    return n;
}

typedef struct {
    void* ctx;
    StlsBytes in, out;
    unsigned char* peer; /* the certificate of the server, DER */
    int peer_n;
    int checked;
} StlsMac;

/* Secure Transport asks for exactly *len bytes; with fewer it is told that it has to come again */
static int stls_mac_in(const void* connection, void* data, size_t* len) {
    StlsMac* m = (StlsMac*)connection;
    size_t want = *len;
    *len = (size_t)stls_get(&m->in, data, (int)want);
    return *len == want ? 0 : STLS_ERR_WOULD_BLOCK;
}

static int stls_mac_out(const void* connection, void* data, size_t* len) {
    StlsMac* m = (StlsMac*)connection;
    if (stls_put(&m->out, data, (int)*len)) return 0;
    *len = 0;
    return -108; /* out of memory */
}

static const char* stls_mac_reason(int s, char* buf) {
    switch (s) {
    case -9800: return "the other side does not keep to the protocol (errSSLProtocol)";
    case -9801: return "the two sides have no cipher in common (errSSLNegotiation)";
    case -9806: return "the other side broke off (errSSLClosedAbort)";
    case -9820: return "the other side got something unexpected (errSSLPeerUnexpectedMsg)";
    case -9824: return "the other side refused (errSSLPeerHandshakeFail). It may want a certificate, or TLS 1.3, which Salivo does not have on the Mac yet";
    case -9825: case -9826: case -9827: case -9828: case -9829: return "the other side does not accept the certificate";
    case -9845: return "a record cannot be decrypted (errSSLDecryptionFail)";
    case -9846: return "the data was changed on the way (errSSLBadRecordMac)";
    case -9847: return "a record is too long (errSSLRecordOverflow)";
    }
    snprintf(buf, 64, "Secure Transport error %d", s);
    return buf;
}

static int stls_sys_cfg_new(StlsConfig* c) {
    if (c->server) { stls_say(c->text, "TLS servers on the Mac are not supported", 0, 0); return STLS_UNSUPPORTED; }
    pthread_once(&stls_once, stls_load);
    if (!stls_loaded) { stls_say(c->text, stls_load_text, 0, 0); return STLS_UNAVAILABLE; }
    return 0;
}

static int stls_sys_cfg_ready(StlsConfig* c) {
    if (c->min_version <= 12) return 0;
    stls_say(c->text, "TLS 1.3 is not possible on the Mac yet: this is a limit of Salivo there, TLS 1.2 is the newest version", 0, 0);
    return STLS_UNSUPPORTED;
}

static void stls_sys_cfg_free(StlsConfig* c) { if (c->native) stls_m.CFRelease(c->native); }

/* The bytes of the base64 text between at and stop, white space aside; -1 when there is something else. out has room for 3/4 of it */
static int stls_mac_base64(const char* at, const char* stop, unsigned char* out) {
    unsigned v = 0;
    int bits = 0, n = 0, pad = 0;
    for (; at < stop; at++) {
        char ch = *at;
        int d;
        if (ch == '\r' || ch == '\n' || ch == ' ' || ch == '\t') continue;
        if (ch == '=') { pad++; continue; }
        if (ch >= 'A' && ch <= 'Z') d = ch - 'A';
        else if (ch >= 'a' && ch <= 'z') d = ch - 'a' + 26;
        else if (ch >= '0' && ch <= '9') d = ch - '0' + 52;
        else if (ch == '+') d = 62;
        else if (ch == '/') d = 63;
        else return -1;
        if (pad) return -1;
        v = v << 6 | (unsigned)d;
        bits += 6;
        if (bits >= 8) { bits -= 8; out[n++] = (unsigned char)(v >> bits); }
    }
    return pad > 2 ? -1 : n;
}

static int stls_sys_trust(StlsConfig* c, const char* pem, int n) {
    static const char begin[] = "-----BEGIN CERTIFICATE-----", end[] = "-----END CERTIFICATE-----";
    void* list = stls_m.CFArrayCreateMutable(0, 0, stls_m.array_calls);
    unsigned char* der = (unsigned char*)malloc((size_t)n + 1);
    int count = 0, bad = !list || !der;
    const char* at = pem;
    while (!bad && (at = strstr(at, begin)) != 0) {
        at += sizeof begin - 1;
        const char* stop = strstr(at, end);
        int len = stop ? stls_mac_base64(at, stop, der) : -1;
        const void* data = len > 0 ? stls_m.CFDataCreate(0, der, len) : 0;
        void* cert = data ? stls_m.SecCertificateCreateWithData(0, data) : 0;
        if (cert) { stls_m.CFArrayAppendValue(list, cert); stls_m.CFRelease(cert); }
        if (data) stls_m.CFRelease(data);
        bad = !cert;
        count++;
        if (stop) at = stop;
    }
    free(der);
    if (bad || count == 0) {
        stls_say(c->text, count ? "a trusted certificate cannot be read" : "no certificate in the list of trusted certificates", 0, 0);
        if (list) stls_m.CFRelease(list);
        return STLS_ARGUMENT;
    }
    if (c->native) stls_m.CFRelease(c->native);
    c->native = list;
    return 0;
}

static int stls_sys_identity(StlsConfig* c, const char* cert, int cn, const char* key, int kn) {
    (void)cert; (void)cn; (void)key; (void)kn;
    stls_say(c->text, "client certificates on the Mac are not supported yet", 0, 0);
    return STLS_UNSUPPORTED;
}

static int stls_sys_eng_new(StlsEngine* e) {
    StlsMac* m = (StlsMac*)calloc(1, sizeof *m);
    if (!m) { stls_say(e->text, "out of memory", 0, 0); return STLS_UNAVAILABLE; }
    e->native = m;
    m->ctx = stls_m.SSLCreateContext(0, 1, 0); /* a client, a stream */
    if (!m->ctx) { stls_say(e->text, "Secure Transport cannot be started", 0, 0); return STLS_UNAVAILABLE; }
    int s = stls_m.SSLSetIOFuncs(m->ctx, stls_mac_in, stls_mac_out);
    if (!s) s = stls_m.SSLSetConnection(m->ctx, m);
    if (!s) s = stls_m.SSLSetProtocolVersionMin(m->ctx, 8);  /* kTLSProtocol12 */
    if (!s) s = stls_m.SSLSetSessionOption(m->ctx, 0, 1);    /* kSSLSessionOptionBreakOnServerAuth */
    stls_m.SSLSetSessionOption(m->ctx, 8, 0);                /* kSSLSessionOptionAllowRenegotiation: off, as it is anyway */
    unsigned char a[16];
    int address = inet_pton(AF_INET, e->host, a) == 1 || inet_pton(AF_INET6, e->host, a) == 1;
    /* the name in the ClientHello; an address must not stand there */
    if (!s && !address) s = stls_m.SSLSetPeerDomainName(m->ctx, e->host, strlen(e->host));
    if (!s && e->alpn_len) {
        void* names = stls_m.CFArrayCreateMutable(0, 0, stls_m.array_calls);
        for (int i = 0; names && i < e->alpn_len; i += 1 + e->alpn[i]) {
            char name[256];
            memcpy(name, e->alpn + i + 1, e->alpn[i]);
            name[e->alpn[i]] = 0;
            const void* t = stls_m.CFStringCreateWithCString(0, name, STLS_UTF8);
            if (t) { stls_m.CFArrayAppendValue(names, t); stls_m.CFRelease(t); }
        }
        s = names ? stls_m.SSLSetALPNProtocols(m->ctx, names) : -108;
        if (names) stls_m.CFRelease(names);
    }
    if (s) {
        char b[64];
        stls_say(e->text, "Secure Transport refuses the settings of this connection: ", stls_mac_reason(s, b), 0);
        return STLS_ARGUMENT;
    }
    return 0;
}

static void stls_sys_eng_free(StlsEngine* e) {
    StlsMac* m = (StlsMac*)e->native;
    if (!m) return;
    if (m->ctx) stls_m.CFRelease(m->ctx);
    free(m->in.p);
    free(m->out.p);
    free(m->peer);
    free(m);
    e->native = 0;
}

/* The check asks a service of the system and needs more stack than a task has, so it gets a thread */
typedef struct { void* trust; void* error; int ok; } StlsMacCheck;
static void* stls_mac_evaluate(void* p) {
    StlsMacCheck* k = (StlsMacCheck*)p;
    k->ok = stls_m.SecTrustEvaluateWithError(k->trust, &k->error) != 0;
    return 0;
}

static int stls_mac_verify(StlsEngine* e) {
    StlsMac* m = (StlsMac*)e->native;
    StlsMacCheck k = { 0, 0, 0 };
    int result = STLS_UNTRUSTED;
    char why[300] = "it cannot be checked";
    if (stls_m.SSLCopyPeerTrust(m->ctx, &k.trust) != 0 || !k.trust) {
        stls_say(e->text, "the server sent no certificate", 0, 0);
        return STLS_UNTRUSTED;
    }
    void* leaf = stls_m.SecTrustGetCertificateAtIndex(k.trust, 0);
    const void* der = leaf ? stls_m.SecCertificateCopyData(leaf) : 0;
    if (der) {
        long n = stls_m.CFDataGetLength(der);
        m->peer = (unsigned char*)malloc((size_t)n + 1);
        if (m->peer) { memcpy(m->peer, stls_m.CFDataGetBytePtr(der), (size_t)n); m->peer_n = (int)n; }
        stls_m.CFRelease(der);
    }
    if (e->cfg->skip_verify) {
        stls_m.CFRelease(k.trust);
        return 0;
    }
    const void* host = stls_m.CFStringCreateWithCString(0, e->host, STLS_UTF8);
    void* policy = host ? stls_m.SecPolicyCreateSSL(1, host) : 0; /* chain, dates, meant for a server, name or address */
    int s = policy ? stls_m.SecTrustSetPolicies(k.trust, policy) : -108;
    if (!s && e->cfg->own_trust) s = stls_m.SecTrustSetAnchorCertificates(k.trust, e->cfg->native);
    if (!s && e->cfg->own_trust) s = stls_m.SecTrustSetAnchorCertificatesOnly(k.trust, 1);
    if (!s) s = stls_m.SecTrustSetNetworkFetchAllowed(k.trust, 0);
    pthread_t thread;
    if (!s && pthread_create(&thread, 0, stls_mac_evaluate, &k) == 0) {
        pthread_join(thread, 0);
        if (k.ok) result = 0;
        else if (k.error) {
            long code = stls_m.CFErrorGetCode(k.error);
            const void* text = stls_m.CFErrorCopyDescription(k.error);
            if (!text || !stls_m.CFStringGetCString(text, why, sizeof why, STLS_UTF8)) snprintf(why, sizeof why, "error %ld", code);
            if (text) stls_m.CFRelease(text);
            if (code == -67818 || code == -67819) result = STLS_EXPIRED; /* expired, not valid yet */
            if (code == -67602) result = STLS_HOSTNAME;
        }
        if (k.error) stls_m.CFRelease(k.error);
    }
    if (policy) stls_m.CFRelease(policy);
    if (host) stls_m.CFRelease(host);
    stls_m.CFRelease(k.trust);
    if (result) {
        char who[300];
        snprintf(who, sizeof who, "the certificate of %s: ", e->host);
        stls_say(e->text, who, why, 0);
    }
    return result;
}

static int stls_sys_handshake(StlsEngine* e) {
    StlsMac* m = (StlsMac*)e->native;
    for (;;) {
        int s = stls_m.SSLHandshake(m->ctx);
        if (s == 0) {
            /* a server without a certificate does not make the handshake stand still */
            if (m->peer || e->cfg->skip_verify) return 0;
            stls_say(e->text, "the server sent no certificate", 0, 0);
            return STLS_UNTRUSTED;
        }
        if (s == STLS_ERR_WOULD_BLOCK) return STLS_WANT;
        if (s == STLS_ERR_AUTH_STOP) {
            if (!m->checked) return STLS_CHECK;
            continue;
        }
        char b[64];
        if (s == -9836) stls_say(e->text, "the TLS handshake failed: the server does not accept TLS 1.2. If it wants TLS 1.3, that is a limit on the Mac: Salivo has no TLS 1.3 there yet", 0, 0);
        else stls_say(e->text, "the TLS handshake failed: ", stls_mac_reason(s, b), 0);
        return STLS_HANDSHAKE;
    }
}

/* Nothing is loaded from the network (SecTrustSetNetworkFetchAllowed), so there is no wait that needs a limit */
static int stls_sys_check(StlsEngine* e, long long ms) {
    (void)ms;
    int v = stls_mac_verify(e);
    if (!v) ((StlsMac*)e->native)->checked = 1;
    return v;
}

static int stls_sys_feed(StlsEngine* e, const unsigned char* p, int n) {
    if (stls_put(&((StlsMac*)e->native)->in, p, n)) return 0;
    stls_say(e->text, "out of memory", 0, 0);
    return STLS_PROTOCOL;
}

static int stls_sys_pending(StlsEngine* e) { StlsMac* m = (StlsMac*)e->native; return m->out.n - m->out.at; }
static int stls_sys_drain(StlsEngine* e, unsigned char* p, int cap) { return stls_get(&((StlsMac*)e->native)->out, p, cap); }

static int stls_mac_failed(StlsEngine* e, int s) {
    char b[64];
    if (s == STLS_ERR_WOULD_BLOCK) return STLS_WANT;
    if (s == STLS_ERR_CLOSED) return STLS_CLOSED;
    if (s == STLS_ERR_AUTH_STOP) stls_say(e->text, "the server wants to negotiate again, which is not supported", 0, 0);
    else stls_say(e->text, "the TLS connection failed: ", stls_mac_reason(s, b), 0);
    return STLS_PROTOCOL;
}

static int stls_sys_read(StlsEngine* e, unsigned char* p, int cap) {
    size_t n = 0;
    int s = stls_m.SSLRead(((StlsMac*)e->native)->ctx, p, (size_t)cap, &n);
    if (n > 0) return (int)n; /* a result that is not 0 comes again the next time */
    return s ? stls_mac_failed(e, s) : STLS_WANT;
}

static int stls_sys_write(StlsEngine* e, const unsigned char* p, int n) {
    size_t done = 0;
    if (n == 0) return 0;
    int s = stls_m.SSLWrite(((StlsMac*)e->native)->ctx, p, (size_t)n, &done);
    if (done > 0) return (int)done;
    return s ? stls_mac_failed(e, s) : STLS_WANT;
}

/* After SSLClose, SSLRead gives errSSLClosedGraceful at once, also for data that has arrived already */
static int stls_sys_half(void) { return 0; }
static void stls_sys_close(StlsEngine* e) { stls_m.SSLClose(((StlsMac*)e->native)->ctx); }

static int stls_sys_info(StlsEngine* e, int what, unsigned char* out, int cap) {
    static const struct { int id; const char* name; } ciphers[] = {
        { 0xC02B, "TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256" }, { 0xC02C, "TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384" },
        { 0xC02F, "TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256" }, { 0xC030, "TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384" },
        { 0xCCA8, "TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256" }, { 0xCCA9, "TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256" },
        { 0xC023, "TLS_ECDHE_ECDSA_WITH_AES_128_CBC_SHA256" }, { 0xC024, "TLS_ECDHE_ECDSA_WITH_AES_256_CBC_SHA384" },
        { 0xC027, "TLS_ECDHE_RSA_WITH_AES_128_CBC_SHA256" }, { 0xC028, "TLS_ECDHE_RSA_WITH_AES_256_CBC_SHA384" },
        { 0xC009, "TLS_ECDHE_ECDSA_WITH_AES_128_CBC_SHA" }, { 0xC00A, "TLS_ECDHE_ECDSA_WITH_AES_256_CBC_SHA" },
        { 0xC013, "TLS_ECDHE_RSA_WITH_AES_128_CBC_SHA" }, { 0xC014, "TLS_ECDHE_RSA_WITH_AES_256_CBC_SHA" },
        { 0x009C, "TLS_RSA_WITH_AES_128_GCM_SHA256" }, { 0x009D, "TLS_RSA_WITH_AES_256_GCM_SHA384" } };
    StlsMac* m = (StlsMac*)e->native;
    char text[260];
    text[0] = 0;
    if (what == 0) {
        int v = 0;
        stls_m.SSLGetNegotiatedProtocolVersion(m->ctx, &v);
        strcpy(text, v == 8 ? "TLSv1.2" : v == 10 ? "TLSv1.3" : "");
    }
    if (what == 1) {
        unsigned char id[4] = { 0, 0, 0, 0 }; /* SSLCipherSuite has 2 bytes on arm64 and 4 on x86-64, the low ones first */
        stls_m.SSLGetNegotiatedCipher(m->ctx, id);
        int v = id[0] | id[1] << 8;
        snprintf(text, sizeof text, "0x%04X", (unsigned)v);
        for (size_t i = 0; i < sizeof ciphers / sizeof ciphers[0]; i++) if (ciphers[i].id == v) strcpy(text, ciphers[i].name);
    }
    if (what == 2) {
        const void* names = 0;
        if (stls_m.SSLCopyALPNProtocols(m->ctx, &names) == 0 && names) {
            if (stls_m.CFArrayGetCount(names) < 1 || !stls_m.CFStringGetCString(stls_m.CFArrayGetValueAtIndex(names, 0), text, sizeof text, STLS_UTF8)) text[0] = 0;
            stls_m.CFRelease(names);
        }
    }
    if (what == 3) {
        if (m->peer_n <= cap && m->peer_n > 0) memcpy(out, m->peer, (size_t)m->peer_n);
        return m->peer_n;
    }
    int n = (int)strlen(text);
    if (n <= cap) memcpy(out, text, (size_t)n);
    return n;
}
