/* SPDX-License-Identifier: FSL-1.1-ALv2 */
/* TLS on Linux: OpenSSL 3, loaded with dlopen at the first use. Nothing of it is needed to build a program, and a program that
 * uses no TLS does not load it. Included by salivo_task_runtime.c after salivo_tls.inc. */

#define STLS_OSSL(X) \
    X(void*, TLS_client_method, (void)) X(void*, TLS_server_method, (void)) X(void*, SSL_CTX_new, (void*)) X(void, SSL_CTX_free, (void*)) \
    X(long, SSL_CTX_ctrl, (void*, int, long, void*)) X(unsigned long long, SSL_CTX_set_options, (void*, unsigned long long)) \
    X(void, SSL_CTX_set_verify, (void*, int, void*)) X(int, SSL_CTX_set_default_verify_paths, (void*)) \
    X(void, SSL_CTX_set_cert_store, (void*, void*)) X(int, SSL_CTX_use_certificate, (void*, void*)) \
    X(int, SSL_CTX_use_PrivateKey, (void*, void*)) X(int, SSL_CTX_check_private_key, (const void*)) \
    X(void, SSL_CTX_set_alpn_select_cb, (void*, void*, void*)) X(int, SSL_CTX_add_client_CA, (void*, void*)) \
    X(int, SSL_CTX_set_session_id_context, (void*, const unsigned char*, unsigned)) \
    X(void*, SSL_new, (void*)) X(void, SSL_free, (void*)) X(void, SSL_set_bio, (void*, void*, void*)) X(void, SSL_set_connect_state, (void*)) \
    X(void, SSL_set_accept_state, (void*)) X(long, SSL_ctrl, (void*, int, long, void*)) X(void*, SSL_get0_param, (void*)) \
    X(int, SSL_set_alpn_protos, (void*, const unsigned char*, unsigned)) X(int, SSL_do_handshake, (void*)) X(int, SSL_read, (void*, void*, int)) \
    X(int, SSL_write, (void*, const void*, int)) X(int, SSL_shutdown, (void*)) X(int, SSL_get_error, (const void*, int)) \
    X(long, SSL_get_verify_result, (const void*)) X(const char*, SSL_get_version, (const void*)) X(const void*, SSL_get_current_cipher, (const void*)) \
    X(const char*, SSL_CIPHER_get_name, (const void*)) X(void, SSL_get0_alpn_selected, (const void*, const unsigned char**, unsigned*)) \
    X(void*, SSL_get1_peer_certificate, (const void*)) \
    X(void*, BIO_new, (const void*)) X(const void*, BIO_s_mem, (void)) X(void*, BIO_new_mem_buf, (const void*, int)) X(int, BIO_free, (void*)) \
    X(int, BIO_read, (void*, void*, int)) X(int, BIO_write, (void*, const void*, int)) X(size_t, BIO_ctrl_pending, (void*)) \
    X(long, BIO_ctrl, (void*, int, long, void*)) \
    X(void*, PEM_read_bio_X509, (void*, void**, void*, void*)) X(void*, PEM_read_bio_PrivateKey, (void*, void**, void*, void*)) \
    X(void, X509_free, (void*)) X(int, i2d_X509, (const void*, unsigned char**)) X(void, EVP_PKEY_free, (void*)) \
    X(void*, X509_STORE_new, (void)) X(void, X509_STORE_free, (void*)) X(int, X509_STORE_add_cert, (void*, void*)) \
    X(int, X509_VERIFY_PARAM_set1_host, (void*, const char*, size_t)) X(int, X509_VERIFY_PARAM_set1_ip_asc, (void*, const char*)) \
    X(void, X509_VERIFY_PARAM_set_hostflags, (void*, unsigned)) X(const char*, X509_verify_cert_error_string, (long)) \
    X(unsigned long, ERR_get_error, (void)) X(unsigned long, ERR_peek_last_error, (void)) X(void, ERR_clear_error, (void)) \
    X(const char*, ERR_reason_error_string, (unsigned long))

static struct {
#define X(r, name, args) r (*name) args;
    STLS_OSSL(X)
#undef X
} stls_o;

static const char stls_names[] =
#define X(r, name, args) #name "\0"
    STLS_OSSL(X)
#undef X
    ;

static pthread_once_t stls_once = PTHREAD_ONCE_INIT;
static int stls_loaded;
static char stls_load_text[400];

static void stls_load(void) {
    /* the version is in the file name: 1.1 is no longer maintained, and a later one has another interface */
    void* lib = dlopen("libssl.so.3", RTLD_NOW | RTLD_LOCAL);
    if (!lib) {
        stls_say(stls_load_text, "TLS needs OpenSSL 3: libssl.so.3 was not found (Debian, Ubuntu: libssl3; Fedora: openssl-libs; Alpine: libssl3)", 0, 0);
        return;
    }
    const char* missing = stls_bind(lib, stls_names, (void**)&stls_o);
    if (missing) {
        stls_say(stls_load_text, "TLS needs OpenSSL 3: libssl.so.3 has no function ", missing, 0);
        return;
    }
    stls_loaded = 1;
}

typedef struct { void *ssl, *in, *out; } StlsOssl;

static const char* stls_reason(void) {
    unsigned long code = stls_o.ERR_peek_last_error();
    const char* r = code ? stls_o.ERR_reason_error_string(code) : 0;
    return r ? r : "no reason given";
}

/* A key with a password is refused; without this function OpenSSL asks for one on the terminal */
static int stls_no_password(char* buf, int size, int rw, void* u) { (void)buf; (void)size; (void)rw; (void)u; return -1; }

static int stls_sys_cfg_new(StlsConfig* c) {
    pthread_once(&stls_once, stls_load);
    if (!stls_loaded) { stls_say(c->text, stls_load_text, 0, 0); return STLS_UNAVAILABLE; }
    stls_o.ERR_clear_error();
    void* x = stls_o.SSL_CTX_new(c->server ? stls_o.TLS_server_method() : stls_o.TLS_client_method());
    if (!x) { stls_say(c->text, "OpenSSL cannot be started: ", stls_reason(), 0); return STLS_UNAVAILABLE; }
    c->native = x;
    stls_o.SSL_CTX_set_options(x, (1ULL << 30) | (1ULL << 17)); /* no renegotiation, no compression */
    stls_o.SSL_CTX_ctrl(x, 33, 1 | 2 | 16, 0); /* partial writes, moving buffer, buffers given back when idle */
    stls_o.SSL_CTX_ctrl(x, 44, 0, 0); /* no session cache */
    return 0;
}

/* A server takes the first of its own names that the client offers, and goes on without one when there is none */
static int stls_alpn_pick(void* ssl, const unsigned char** out, unsigned char* outlen, const unsigned char* in, unsigned inlen, void* arg) {
    StlsConfig* c = (StlsConfig*)arg;
    (void)ssl;
    for (int i = 0; i < c->alpn_len; i += 1 + c->alpn[i]) {
        for (unsigned j = 0; j < inlen; j += 1u + in[j]) {
            if (in[j] == c->alpn[i] && memcmp(in + j + 1, c->alpn + i + 1, in[j]) == 0) {
                *out = in + j + 1;
                *outlen = in[j];
                return 0;
            }
        }
    }
    return 3; /* SSL_TLSEXT_ERR_NOACK */
}

static int stls_sys_cfg_ready(StlsConfig* c) {
    void* x = c->native;
    stls_o.ERR_clear_error();
    int mode = c->skip_verify ? 0 : !c->server ? 1 : c->require_client ? 1 | 2 : 0; /* SSL_VERIFY_PEER, _FAIL_IF_NO_PEER_CERT */
    stls_o.SSL_CTX_set_verify(x, mode, 0);
    if (!c->server && !c->skip_verify && !c->own_trust && stls_o.SSL_CTX_set_default_verify_paths(x) != 1) {
        stls_say(c->text, "the trusted certificates of the system cannot be read: ", stls_reason(), 0);
        return STLS_UNAVAILABLE;
    }
    if (c->server && c->alpn_len) stls_o.SSL_CTX_set_alpn_select_cb(x, (void*)stls_alpn_pick, c);
    if (c->server && c->require_client) stls_o.SSL_CTX_set_session_id_context(x, (const unsigned char*)"salivo", 6);
    return 0;
}

static void stls_sys_cfg_free(StlsConfig* c) { if (c->native) stls_o.SSL_CTX_free(c->native); }

static int stls_sys_trust(StlsConfig* c, const char* pem, int n) {
    stls_o.ERR_clear_error();
    void* b = stls_o.BIO_new_mem_buf(pem, n);
    void* store = stls_o.X509_STORE_new();
    int count = 0, bad = !b || !store;
    while (!bad) {
        void* x = stls_o.PEM_read_bio_X509(b, 0, (void*)stls_no_password, 0);
        if (!x) break;
        if (stls_o.X509_STORE_add_cert(store, x) != 1) bad = 1;
        /* a server names these to its clients */
        if (c->server) stls_o.SSL_CTX_add_client_CA(c->native, x);
        stls_o.X509_free(x);
        count++;
    }
    /* the end of the text is "no start line" (108); anything else is a damaged certificate */
    unsigned long last = stls_o.ERR_peek_last_error();
    if (count > 0 && !bad && (last & 0x7fffff) == 108) {
        stls_o.SSL_CTX_set_cert_store(c->native, store);
        store = 0;
    } else {
        bad = 1;
        if (count == 0 && (last & 0x7fffff) == 108) stls_say(c->text, "no certificate in the list of trusted certificates", 0, 0);
        else stls_say(c->text, "a trusted certificate cannot be read: ", stls_reason(), 0);
    }
    if (store) stls_o.X509_STORE_free(store);
    if (b) stls_o.BIO_free(b);
    stls_o.ERR_clear_error();
    return bad ? STLS_ARGUMENT : 0;
}

static int stls_sys_identity(StlsConfig* c, const char* cert, int cn, const char* key, int kn) {
    int ok = 0, count = 0;
    stls_o.ERR_clear_error();
    void* b = stls_o.BIO_new_mem_buf(cert, cn);
    while (b) {
        void* x = stls_o.PEM_read_bio_X509(b, 0, (void*)stls_no_password, 0);
        if (!x) break;
        /* the first is the own one, the others lead to the authority (SSL_CTRL_CHAIN_CERT, with a reference of its own) */
        ok = count == 0 ? stls_o.SSL_CTX_use_certificate(c->native, x) == 1 : stls_o.SSL_CTX_ctrl(c->native, 89, 1, x) == 1;
        stls_o.X509_free(x);
        count++;
        if (!ok) break;
    }
    if (b) stls_o.BIO_free(b);
    if (!ok || (stls_o.ERR_peek_last_error() & 0x7fffff) != 108) {
        stls_say(c->text, "the own certificate cannot be used: ", count ? stls_reason() : "there is none in the text", 0);
        stls_o.ERR_clear_error();
        return STLS_ARGUMENT;
    }
    stls_o.ERR_clear_error();
    b = stls_o.BIO_new_mem_buf(key, kn);
    void* k = b ? stls_o.PEM_read_bio_PrivateKey(b, 0, (void*)stls_no_password, 0) : 0;
    if (b) stls_o.BIO_free(b);
    if (!k) stls_say(c->text, "the private key cannot be read (a key with a password has to be converted first): ", stls_reason(), 0);
    else if (stls_o.SSL_CTX_use_PrivateKey(c->native, k) != 1 || stls_o.SSL_CTX_check_private_key(c->native) != 1)
        stls_say(c->text, "the private key cannot be used with this certificate: ", stls_reason(), 0);
    else ok = 2;
    if (k) stls_o.EVP_PKEY_free(k);
    stls_o.ERR_clear_error();
    return ok == 2 ? 0 : STLS_ARGUMENT;
}

static int stls_is_ip(const char* h) {
    unsigned char a[16];
    return inet_pton(AF_INET, h, a) == 1 || inet_pton(AF_INET6, h, a) == 1;
}

static int stls_sys_eng_new(StlsEngine* e) {
    StlsConfig* c = e->cfg;
    StlsOssl* o = (StlsOssl*)calloc(1, sizeof *o);
    if (!o) return STLS_UNAVAILABLE;
    e->native = o;
    stls_o.ERR_clear_error();
    o->ssl = stls_o.SSL_new(c->native);
    o->in = stls_o.BIO_new(stls_o.BIO_s_mem());
    o->out = stls_o.BIO_new(stls_o.BIO_s_mem());
    if (!o->ssl || !o->in || !o->out) {
        if (o->in) stls_o.BIO_free(o->in);
        if (o->out) stls_o.BIO_free(o->out);
        stls_say(e->text, "out of memory", 0, 0);
        return STLS_UNAVAILABLE;
    }
    stls_o.BIO_ctrl(o->in, 130, -1, 0); /* BIO_set_mem_eof_return: empty means "later", not "over" */
    stls_o.BIO_ctrl(o->out, 130, -1, 0);
    stls_o.SSL_set_bio(o->ssl, o->in, o->out);
    int ok = stls_o.SSL_ctrl(o->ssl, 123, c->min_version == 13 ? 0x0304 : 0x0303, 0) == 1;
    if (c->server) {
        stls_o.SSL_set_accept_state(o->ssl);
    } else {
        stls_o.SSL_set_connect_state(o->ssl);
        if (e->alpn_len) ok = ok && stls_o.SSL_set_alpn_protos(o->ssl, e->alpn, (unsigned)e->alpn_len) == 0;
        void* param = stls_o.SSL_get0_param(o->ssl);
        if (stls_is_ip(e->host)) {
            ok = ok && stls_o.X509_VERIFY_PARAM_set1_ip_asc(param, e->host) == 1;
        } else {
            /* no wildcards inside a label (f*o.example), and the names of the host stand in the SAN, never in the subject */
            stls_o.X509_VERIFY_PARAM_set_hostflags(param, 4 | 0x20);
            ok = ok && stls_o.X509_VERIFY_PARAM_set1_host(param, e->host, 0) == 1;
            ok = ok && stls_o.SSL_ctrl(o->ssl, 55, 0, e->host) == 1; /* SNI */
        }
    }
    if (!ok) {
        stls_say(e->text, "OpenSSL refuses the settings of this connection: ", stls_reason(), 0);
        return STLS_ARGUMENT;
    }
    return 0;
}

static void stls_sys_eng_free(StlsEngine* e) {
    StlsOssl* o = (StlsOssl*)e->native;
    if (!o) return;
    if (o->ssl) stls_o.SSL_free(o->ssl);
    free(o);
    e->native = 0;
}

static int stls_sys_handshake(StlsEngine* e) {
    StlsOssl* o = (StlsOssl*)e->native;
    stls_o.ERR_clear_error();
    int r = stls_o.SSL_do_handshake(o->ssl);
    if (r == 1) return 0;
    int why = stls_o.SSL_get_error(o->ssl, r);
    if (why == 2 || why == 3) return STLS_WANT;
    long v = e->cfg->skip_verify ? 0 : stls_o.SSL_get_verify_result(o->ssl);
    if (v == 0) {
        stls_say(e->text, "the TLS handshake failed: ", stls_reason(), 0);
        return STLS_HANDSHAKE;
    }
    char who[300];
    if (e->cfg->server) snprintf(who, sizeof who, "the certificate of the client: ");
    else snprintf(who, sizeof who, "the certificate of %s: ", e->host);
    stls_say(e->text, who, stls_o.X509_verify_cert_error_string(v), 0);
    if (v == 9 || v == 10) return STLS_EXPIRED; /* not yet valid, expired */
    if (v == 62 || v == 64) return STLS_HOSTNAME;
    return STLS_UNTRUSTED;
}

/* OpenSSL checks inside the handshake and only reads files */
static int stls_sys_check(StlsEngine* e, long long ms) { (void)e; (void)ms; return 0; }

static int stls_sys_feed(StlsEngine* e, const unsigned char* p, int n) {
    StlsOssl* o = (StlsOssl*)e->native;
    if (stls_o.BIO_write(o->in, p, n) == n) return 0;
    stls_say(e->text, "out of memory", 0, 0);
    return STLS_PROTOCOL;
}

static int stls_sys_pending(StlsEngine* e) { return (int)stls_o.BIO_ctrl_pending(((StlsOssl*)e->native)->out); }

static int stls_sys_drain(StlsEngine* e, unsigned char* p, int cap) {
    int r = stls_o.BIO_read(((StlsOssl*)e->native)->out, p, cap);
    return r > 0 ? r : 0;
}

static int stls_io_error(StlsEngine* e, int r) {
    StlsOssl* o = (StlsOssl*)e->native;
    int why = stls_o.SSL_get_error(o->ssl, r);
    if (why == 2 || why == 3) return STLS_WANT;
    if (why == 6) return STLS_CLOSED;
    stls_say(e->text, "the TLS connection failed: ", stls_reason(), 0);
    return STLS_PROTOCOL;
}

static int stls_sys_read(StlsEngine* e, unsigned char* p, int cap) {
    stls_o.ERR_clear_error();
    int r = stls_o.SSL_read(((StlsOssl*)e->native)->ssl, p, cap);
    return r > 0 ? r : stls_io_error(e, r);
}

static int stls_sys_write(StlsEngine* e, const unsigned char* p, int n) {
    if (n == 0) return 0;
    stls_o.ERR_clear_error();
    int r = stls_o.SSL_write(((StlsOssl*)e->native)->ssl, p, n);
    return r > 0 ? r : stls_io_error(e, r);
}

static int stls_sys_half(void) { return 1; }
static void stls_sys_close(StlsEngine* e) {
    stls_o.ERR_clear_error();
    stls_o.SSL_shutdown(((StlsOssl*)e->native)->ssl);
    stls_o.ERR_clear_error();
}

static int stls_sys_info(StlsEngine* e, int what, unsigned char* out, int cap) {
    StlsOssl* o = (StlsOssl*)e->native;
    const unsigned char* s = 0;
    unsigned n = 0;
    if (what == 0) s = (const unsigned char*)stls_o.SSL_get_version(o->ssl);
    if (what == 1) s = (const unsigned char*)stls_o.SSL_CIPHER_get_name(stls_o.SSL_get_current_cipher(o->ssl));
    if (what == 2) stls_o.SSL_get0_alpn_selected(o->ssl, &s, &n);
    if (what == 3) {
        void* x = stls_o.SSL_get1_peer_certificate(o->ssl);
        int len = x ? stls_o.i2d_X509(x, 0) : 0;
        if (len > 0 && len <= cap) { unsigned char* at = out; stls_o.i2d_X509(x, &at); }
        if (x) stls_o.X509_free(x);
        return len > 0 ? len : 0;
    }
    if (!s) return 0;
    if (what < 2) n = (unsigned)strlen((const char*)s);
    if ((int)n <= cap) memcpy(out, s, n);
    return (int)n;
}
