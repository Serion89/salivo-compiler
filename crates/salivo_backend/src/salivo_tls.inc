/* SPDX-License-Identifier: FSL-1.1-ALv2 */
/* TLS for std.tls: the part that is the same on every system. The protocol itself is the system's: salivo_tls_openssl.inc
 * (Linux: OpenSSL 3, loaded at the first use), salivo_tls_schannel.inc (Windows), salivo_tls_mac.inc (Secure Transport).
 *
 * An engine only moves bytes and never touches a socket: what the network gave goes in with feed, what it is to get comes out
 * with drain; read and write are the plain side. std/tls.sal connects it to the sockets.
 *
 * Every address and length is a long long. Results: 0 or more is success; STLS_WANT: nothing more without bytes from the
 * network; otherwise one of the codes below, and salivo_c_tls_text gives a sentence on it. An engine may be used by several
 * threads, each call holds its lock. A configuration is finished before the first engine is made from it.
 * Included by salivo_task_runtime.c for Stage 3 programs only, before the system's file. */

#ifndef _WIN32
#include <dlfcn.h>
#endif

#define STLS_WANT (-100)
#define STLS_CHECK (-101)   /* only from a handshake: now salivo_c_tls_check, which may wait for the system */
#define STLS_LATE (-4)      /* the time is over; the same number as in the sockets */
#define STLS_EXPIRED (-201)
#define STLS_UNTRUSTED (-202)
#define STLS_HOSTNAME (-203)
#define STLS_HANDSHAKE (-204)
#define STLS_CLOSED (-205)    /* the other side said that it is done, or this one did */
#define STLS_TRUNCATED (-206) /* the connection ended without that */
#define STLS_UNAVAILABLE (-207)
#define STLS_UNSUPPORTED (-208)
#define STLS_ARGUMENT (-209)
#define STLS_PROTOCOL (-210) /* damaged or forged data, or an alert, after the handshake */

#define STLS_P(a) ((unsigned char*)(uintptr_t)(a))

typedef struct {
    volatile long long refs;
    int server;
    int min_version; /* 12 or 13 */
    int skip_verify;
    int require_client;
    int own_trust;   /* the trusted certificates were named: the system's do not count */
    int state;       /* 0, or why no connection can be made with it */
    int ready;       /* the settings were given to the system's TLS */
    unsigned char alpn[256]; /* as in the ClientHello: a length byte before each name */
    int alpn_len;
    long long timeout_ms; /* for a handshake; std/tls.sal keeps to it */
    char text[400];
    void* native;    /* of the system file */
} StlsConfig;

typedef struct {
    StlsConfig* cfg;
    int done;        /* the handshake */
    int failed;      /* a code that every later call gives again */
    int eof;         /* the network has no more bytes */
    int closed;      /* close_notify was sent */
    int over;        /* how the reading side came to its end (STLS_CLOSED, STLS_TRUNCATED): later reads give it again, whatever the system says after stls_sys_close */
    char host[256];
    unsigned char alpn[256];
    int alpn_len;
    char text[400];
    void* native;
#ifdef _WIN32
    SRWLOCK lock, gates[2];
#else
    pthread_mutex_t lock, gates[2];
#endif
} StlsEngine;

static void stls_say(char* text, const char* a, const char* b, const char* c) {
    snprintf(text, 400, "%s%s%s", a, b ? b : "", c ? c : "");
}

static int stls_fail(StlsEngine* e, int code) {
    e->failed = code;
    return code;
}

#ifndef _WIN32
/* Fills a struct of function pointers from a library; names has one text for each, in the same order. The names stand in an array of
 * their own, so that the linker drops them from programs without TLS. Gives the first name that is missing, or 0 */
static const char* stls_bind(void* lib, const char* names, void** slots) {
    for (; *names; names += strlen(names) + 1) if (!(*slots++ = dlsym(lib, names))) return names;
    return 0;
}
#endif

/* What a system file has to offer. cfg_... and eng_new give 0 or a code; the others are called with the lock held */
static int stls_sys_cfg_new(StlsConfig* c);
/* once, before the first engine: the settings are complete */
static int stls_sys_cfg_ready(StlsConfig* c);
static void stls_sys_cfg_free(StlsConfig* c);
static int stls_sys_trust(StlsConfig* c, const char* pem, int n);
static int stls_sys_identity(StlsConfig* c, const char* cert, int cn, const char* key, int kn);
static int stls_sys_eng_new(StlsEngine* e);
static void stls_sys_eng_free(StlsEngine* e);
static int stls_sys_handshake(StlsEngine* e);
/* After STLS_CHECK: looks at the certificate for at most ms milliseconds (0: no limit). 0, a code, or STLS_LATE */
static int stls_sys_check(StlsEngine* e, long long ms);
static int stls_sys_feed(StlsEngine* e, const unsigned char* p, int n);
static int stls_sys_drain(StlsEngine* e, unsigned char* p, int cap);
static int stls_sys_pending(StlsEngine* e);
static int stls_sys_read(StlsEngine* e, unsigned char* p, int cap);
static int stls_sys_write(StlsEngine* e, const unsigned char* p, int n);
static void stls_sys_close(StlsEngine* e);
/* Whether reading goes on after stls_sys_close */
static int stls_sys_half(void);
/* what: 0 version, 1 cipher, 2 ALPN name, 3 certificate of the other side (DER); the length of the whole value */
static int stls_sys_info(StlsEngine* e, int what, unsigned char* out, int cap);

#ifdef _WIN32
#define STLS_LOCK(m) AcquireSRWLockExclusive(m)
#define STLS_UNLOCK(m) ReleaseSRWLockExclusive(m)
#else
#define STLS_LOCK(m) pthread_mutex_lock(m)
#define STLS_UNLOCK(m) pthread_mutex_unlock(m)
#endif

#ifdef _WIN32
static SRWLOCK stls_ready_lock = SRWLOCK_INIT;
#else
static pthread_mutex_t stls_ready_lock = PTHREAD_MUTEX_INITIALIZER;
#endif

/* A new configuration, 0 when out of memory. Whether TLS is there at all is told by salivo_c_tls_state */
long long salivo_c_tls_config(long long server) {
    StlsConfig* c = (StlsConfig*)calloc(1, sizeof *c);
    if (!c) return 0;
    c->refs = 1;
    c->server = server != 0;
    c->min_version = 12;
    c->timeout_ms = 10000;
    c->state = stls_sys_cfg_new(c);
    return (long long)(uintptr_t)c;
}

void salivo_c_tls_config_ref(long long cfg) { __atomic_add_fetch(&((StlsConfig*)STLS_P(cfg))->refs, 1, __ATOMIC_RELAXED); }

void salivo_c_tls_config_unref(long long cfg) {
    StlsConfig* c = (StlsConfig*)STLS_P(cfg);
    if (!c || __atomic_sub_fetch(&c->refs, 1, __ATOMIC_ACQ_REL) != 0) return;
    stls_sys_cfg_free(c);
    free(c);
}

long long salivo_c_tls_timeout(long long cfg) { return ((StlsConfig*)STLS_P(cfg))->timeout_ms; }
long long salivo_c_tls_is_server(long long cfg) { return ((StlsConfig*)STLS_P(cfg))->server; }
long long salivo_c_tls_state(long long cfg) { return ((StlsConfig*)STLS_P(cfg))->state; }

/* what: 1 the trusted certificates (PEM at p), 2 own certificate chain and key (PEM at p and q), 3 minimum version n (12, 13),
 * 4 ALPN names as in the ClientHello, 5 no check of the other side, 6 a server asks for a client certificate, 7 the time for a
 * handshake in milliseconds (n, 0: no limit), 8 like 4, when there are no names yet */
long long salivo_c_tls_set(long long cfg, long long what, long long p, long long n, long long q, long long qn) {
    StlsConfig* c = (StlsConfig*)STLS_P(cfg);
    if (c->state) return c->state;
    if (what == 8 && (c->alpn_len || c->ready)) return 0;
    if (c->ready) {
        stls_say(c->text, "these TLS settings are in use already: make new ones for a change", 0, 0);
        return STLS_ARGUMENT;
    }
    if (n < 0 || qn < 0 || n > (1 << 26) || qn > (1 << 26)) return STLS_ARGUMENT;
    if (what == 1) {
        int r = stls_sys_trust(c, (const char*)STLS_P(p), (int)n);
        /* a list that could not be read must not leave the system's list in force */
        if (r == 0) c->own_trust = 1; else c->state = r;
        return r;
    }
    if (what == 2) {
        int r = stls_sys_identity(c, (const char*)STLS_P(p), (int)n, (const char*)STLS_P(q), (int)qn);
        if (r) c->state = r;
        return r;
    }
    if (what == 3) {
        if (n != 12 && n != 13) { stls_say(c->text, "the minimum version is 12 (TLS 1.2) or 13 (TLS 1.3)", 0, 0); return STLS_ARGUMENT; }
        c->min_version = (int)n;
        return 0;
    }
    if (what == 4 || what == 8) {
        if (n > (long long)sizeof c->alpn) { stls_say(c->text, "the protocol names are longer than 255 bytes together", 0, 0); return STLS_ARGUMENT; }
        memcpy(c->alpn, STLS_P(p), (size_t)n);
        c->alpn_len = (int)n;
        return 0;
    }
    if (what == 5) { c->skip_verify = 1; return 0; }
    if (what == 6) { c->require_client = 1; return 0; }
    if (what == 7) { c->timeout_ms = n; return 0; }
    return STLS_ARGUMENT;
}

/* The sentence on the last error of a configuration (engine 0) or an engine */
long long salivo_c_tls_text(long long cfg, long long engine, long long out, long long cap) {
    const char* t = "";
    if (engine) t = ((StlsEngine*)STLS_P(engine))->text;
    if (!*t && cfg) t = ((StlsConfig*)STLS_P(cfg))->text;
    size_t n = strlen(t);
    if ((long long)n >= cap) n = (size_t)cap - 1;
    memcpy(STLS_P(out), t, n);
    STLS_P(out)[n] = 0;
    return (long long)n;
}

/* A new engine for a connection to host (a client) or from a client (host empty); 0 and the code at *code on failure. alpn: the
 * names to offer when the configuration has none, with commas between them */
long long salivo_c_tls_engine(long long cfg, long long host, long long alpn, long long code) {
    StlsConfig* c = (StlsConfig*)STLS_P(cfg);
    long long* out = (long long*)STLS_P(code);
    const char* h = (const char*)STLS_P(host);
    STLS_LOCK(&stls_ready_lock);
    if (!c->state && !c->ready) {
        c->state = stls_sys_cfg_ready(c);
        c->ready = 1;
    }
    *out = c->state;
    STLS_UNLOCK(&stls_ready_lock);
    if (*out) return 0;
    *out = STLS_ARGUMENT;
    if (!h || strlen(h) >= sizeof ((StlsEngine*)0)->host || (!c->server && !*h)) {
        stls_say(c->text, "a TLS client needs the name of the host, of at most 255 bytes", 0, 0);
        return 0;
    }
    StlsEngine* e = (StlsEngine*)calloc(1, sizeof *e);
    *out = STLS_UNAVAILABLE;
    if (!e) return 0;
    e->cfg = c;
    strcpy(e->host, h);
    if (c->alpn_len) { memcpy(e->alpn, c->alpn, (size_t)c->alpn_len); e->alpn_len = c->alpn_len; }
    else for (const char* a = (const char*)STLS_P(alpn); a && *a;) {
        size_t k = strcspn(a, ",");
        if (k > 0 && e->alpn_len + 1 + k <= sizeof e->alpn) {
            e->alpn[e->alpn_len] = (unsigned char)k;
            memcpy(e->alpn + e->alpn_len + 1, a, k);
            e->alpn_len += 1 + (int)k;
        }
        a += k + (a[k] == ',');
    }
    /* the dot that marks a complete name is not part of it in a certificate */
    size_t n = strlen(e->host);
    if (n > 1 && e->host[n - 1] == '.') e->host[n - 1] = 0;
#ifdef _WIN32
    InitializeSRWLock(&e->lock);
    for (int i = 0; i < 2; i++) InitializeSRWLock(&e->gates[i]);
#else
    pthread_mutex_init(&e->lock, 0);
    for (int i = 0; i < 2; i++) pthread_mutex_init(&e->gates[i], 0);
#endif
    salivo_c_tls_config_ref(cfg);
    int r = stls_sys_eng_new(e);
    if (r) {
        memcpy(c->text, e->text, sizeof c->text);
        stls_sys_eng_free(e);
        free(e);
        salivo_c_tls_config_unref(cfg);
        *out = r;
        return 0;
    }
    *out = 0;
    return (long long)(uintptr_t)e;
}

void salivo_c_tls_free(long long engine) {
    StlsEngine* e = (StlsEngine*)STLS_P(engine);
    if (!e) return;
    long long cfg = (long long)(uintptr_t)e->cfg;
    stls_sys_eng_free(e);
#ifndef _WIN32
    pthread_mutex_destroy(&e->lock);
    for (int i = 0; i < 2; i++) pthread_mutex_destroy(&e->gates[i]);
#endif
    free(e);
    salivo_c_tls_config_unref(cfg);
}

/* Goes on with the handshake: 0 when it is done */
long long salivo_c_tls_handshake(long long engine) {
    StlsEngine* e = (StlsEngine*)STLS_P(engine);
    STLS_LOCK(&e->lock);
    int r = e->failed;
    if (!r && !e->done) {
        r = stls_sys_handshake(e);
        if (r == 0) e->done = 1;
        else if (r == STLS_WANT && e->eof) {
            stls_say(e->text, "the connection ended during the TLS handshake", 0, 0);
            r = stls_fail(e, STLS_HANDSHAKE);
        } else if (r != STLS_WANT && r != STLS_CHECK) stls_fail(e, r);
    }
    STLS_UNLOCK(&e->lock);
    return r;
}

/* The check of the certificate, where the handshake asks for it (STLS_CHECK). Windows may load a root certificate from the network
 * for it, so this must not run on a thread that other tasks need. 0: go on with the handshake */
long long salivo_c_tls_check(long long engine, long long ms) {
    StlsEngine* e = (StlsEngine*)STLS_P(engine);
    STLS_LOCK(&e->lock);
    int r = e->failed;
    if (!r) {
        r = stls_sys_check(e, ms);
        if (r) stls_fail(e, r);
    }
    STLS_UNLOCK(&e->lock);
    return r;
}

/* n bytes from the network; n 0: there are no more */
long long salivo_c_tls_feed(long long engine, long long p, long long n) {
    StlsEngine* e = (StlsEngine*)STLS_P(engine);
    STLS_LOCK(&e->lock);
    int r = 0;
    if (n <= 0) e->eof = 1;
    else if (!e->failed) r = stls_sys_feed(e, STLS_P(p), (int)n);
    if (r < 0) stls_fail(e, r);
    STLS_UNLOCK(&e->lock);
    return r;
}

/* Takes up to cap bytes for the network; 0: there are none. Also works after a failure, for the alert that tells the reason */
long long salivo_c_tls_drain(long long engine, long long p, long long cap) {
    StlsEngine* e = (StlsEngine*)STLS_P(engine);
    STLS_LOCK(&e->lock);
    int r = stls_sys_drain(e, STLS_P(p), (int)cap);
    STLS_UNLOCK(&e->lock);
    return r;
}

long long salivo_c_tls_pending(long long engine) {
    StlsEngine* e = (StlsEngine*)STLS_P(engine);
    STLS_LOCK(&e->lock);
    int r = stls_sys_pending(e);
    STLS_UNLOCK(&e->lock);
    return r;
}

/* Up to cap plain bytes. STLS_CLOSED: the other side is done. STLS_TRUNCATED: the connection broke off */
long long salivo_c_tls_read(long long engine, long long p, long long cap) {
    StlsEngine* e = (StlsEngine*)STLS_P(engine);
    STLS_LOCK(&e->lock);
    int r = e->failed ? e->failed : e->over;
    if (!r) {
        r = stls_sys_read(e, STLS_P(p), cap > (1 << 30) ? (1 << 30) : (int)cap);
        if (r == STLS_WANT && e->eof) {
            stls_say(e->text, "the connection ended without the TLS message that says so: data may be missing", 0, 0);
            r = STLS_TRUNCATED;
        }
        if (r == STLS_CLOSED || r == STLS_TRUNCATED) e->over = r;
        /* the reading side can be over while the writing side goes on */
        if (r == STLS_PROTOCOL) stls_fail(e, r);
    }
    STLS_UNLOCK(&e->lock);
    return r;
}

/* Encrypts up to n bytes and gives how many it took; they wait for drain */
long long salivo_c_tls_write(long long engine, long long p, long long n) {
    StlsEngine* e = (StlsEngine*)STLS_P(engine);
    STLS_LOCK(&e->lock);
    int r = e->failed;
    if (!r && e->closed) r = STLS_CLOSED;
    if (!r) {
        r = stls_sys_write(e, STLS_P(p), n > 16384 ? 16384 : (int)n);
        if (r < 0 && r != STLS_WANT) stls_fail(e, r);
    }
    STLS_UNLOCK(&e->lock);
    return r;
}

/* 1 when this side can end alone: nothing that the other side still sends is lost by it */
long long salivo_c_tls_half(long long engine) {
    StlsEngine* e = (StlsEngine*)STLS_P(engine);
    STLS_LOCK(&e->lock);
    int r = stls_sys_half() || e->over || e->failed || e->closed;
    STLS_UNLOCK(&e->lock);
    return r;
}

/* Says that this side is done (close_notify) */
void salivo_c_tls_close(long long engine) {
    StlsEngine* e = (StlsEngine*)STLS_P(engine);
    STLS_LOCK(&e->lock);
    if (e->done && !e->failed && !e->closed) stls_sys_close(e);
    e->closed = 1;
    STLS_UNLOCK(&e->lock);
}

/* After a write that was cut off in the middle: nothing may follow it on this connection */
void salivo_c_tls_break(long long engine) {
    StlsEngine* e = (StlsEngine*)STLS_P(engine);
    STLS_LOCK(&e->lock);
    if (!e->failed) {
        stls_say(e->text, "an earlier write was cut off in the middle", 0, 0);
        stls_fail(e, STLS_PROTOCOL);
    }
    STLS_UNLOCK(&e->lock);
}

long long salivo_c_tls_info(long long engine, long long what, long long out, long long cap) {
    StlsEngine* e = (StlsEngine*)STLS_P(engine);
    STLS_LOCK(&e->lock);
    int r = e->done ? stls_sys_info(e, (int)what, STLS_P(out), (int)cap) : 0;
    STLS_UNLOCK(&e->lock);
    return r;
}

/* For the blocking sockets of std.net: gate 0 is held by the thread that reads from the network, gate 1 by the one that writes.
 * op 0 leaves, 1 enters, 2 enters when nobody is inside (1: done) */
long long salivo_c_tls_gate(long long engine, long long which, long long op) {
    StlsEngine* e = (StlsEngine*)STLS_P(engine);
#ifdef _WIN32
    if (op == 2) return TryAcquireSRWLockExclusive(&e->gates[which]) != 0;
#else
    if (op == 2) return pthread_mutex_trylock(&e->gates[which]) == 0;
#endif
    if (op) STLS_LOCK(&e->gates[which]); else STLS_UNLOCK(&e->gates[which]);
    return 1;
}

/* A blocking socket gives up waiting after ms milliseconds (0: never) */
void salivo_c_tls_socket_wait(long long s, long long ms) {
#ifdef _WIN32
    DWORD v = ms > 0x7fffffff ? 0x7fffffff : (DWORD)ms;
    setsockopt((SOCKET)s, SOL_SOCKET, SO_RCVTIMEO, (const char*)&v, sizeof v);
    setsockopt((SOCKET)s, SOL_SOCKET, SO_SNDTIMEO, (const char*)&v, sizeof v);
#else
    struct timeval v;
    memset(&v, 0, sizeof v);
    v.tv_sec = (time_t)(ms / 1000);
    v.tv_usec = (suseconds_t)(ms % 1000 * 1000);
    setsockopt((int)s, SOL_SOCKET, SO_RCVTIMEO, &v, sizeof v);
    setsockopt((int)s, SOL_SOCKET, SO_SNDTIMEO, &v, sizeof v);
#endif
}
