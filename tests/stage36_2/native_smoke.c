/* Stage 36.2 native smoke test: drives the HTTP transport through its C ABI on any platform that
 * has a 36.1 backend, without the Salivo toolchain. Used to check the POSIX (epoll / poll)
 * transport where only a C compiler is available:
 *   cc -O2 -pthread tests/stage36_2/native_smoke.c -o smoke && ./smoke
 * Covers HTTP/1.1 keep-alive + chunked upload, HTTP/2 multiplexing, a 1 MiB download under
 * flow control, RST_STREAM, PING, GOAWAY, and leak-free shutdown. Exit 0 = pass. */
#include "../../crates/salivo_backend/src/salivo_aio_runtime.c"

/* Defined by salivo_task_runtime.c in a Salivo program; this harness links the transport alone */
void (*salivo_aio_blocking_hook)(const char* what);
int (*salivo_aio_offload_hook)(long long (*fn)(long long), long long arg, long long* out);

#define CHECK(c, what)                                              \
    do {                                                            \
        if (!(c)) {                                                 \
            fprintf(stderr, "FAIL: %s (line %d)\n", what, __LINE__); \
            _Exit(1);                                               \
        }                                                           \
    } while (0)

static int64_t g_port;
static char g_body[1 << 20];

static int64_t stream_task(int64_t ex) {
    char* path = salivo_aio_http_text_str(ex, 2);
    char* method = salivo_aio_http_text_str(ex, 0);
    if (strcmp(method, "CONNECT") == 0) {
        char* auth = salivo_aio_http_text_str(ex, 4);
        CHECK(salivo_aio_http_send(ex, 200, (int64_t)strlen(auth)) == 0 && salivo_aio_http_write_text(ex, auth) == 0 &&
              salivo_aio_http_finish(ex) == 0, "CONNECT response");
        free(auth);
    } else if (strcmp(path, "/hdr") == 0) {
        char* v = salivo_aio_http_header_str(ex, "x-test", 0);
        CHECK(salivo_aio_http_send(ex, 200, (int64_t)strlen(v)) == 0 && salivo_aio_http_write_text(ex, v) == 0 &&
              salivo_aio_http_finish(ex) == 0, "hdr response");
        free(v);
    } else if (strcmp(path, "/205") == 0) {
        CHECK(salivo_aio_http_send(ex, 205, 5) == 0, "205 head");
        CHECK(salivo_aio_http_write_text(ex, "hello") == 0 && salivo_aio_http_finish(ex) == 0, "205 finish");
    } else if (strcmp(path, "/big") == 0) {
        CHECK(salivo_aio_http_send(ex, 200, sizeof g_body) == 0, "big head");
        CHECK(salivo_aio_http_write(ex, (int64_t)(intptr_t)g_body, sizeof g_body) == 0, "big body");
        CHECK(salivo_aio_http_finish(ex) == 0, "big finish");
    } else if (strcmp(path, "/hang") == 0) {
        int64_t r;
        while ((r = salivo_aio_http_next_chunk(ex)) > 0) {}
        CHECK(r == HE_RESET, "server sees the reset");
    } else {
        int64_t total = 0, r;
        while ((r = salivo_aio_http_next_chunk(ex)) > 0) total += r;
        char text[64];
        snprintf(text, sizeof text, "%s %lld", path, (long long)total);
        CHECK(salivo_aio_http_send(ex, 200, (int64_t)strlen(text)) == 0, "head");
        CHECK(salivo_aio_http_write_text(ex, text) == 0, "body");
        CHECK(salivo_aio_http_finish(ex) == 0, "finish");
    }
    free(path);
    free(method);
    salivo_aio_http_free(ex);
    return 0;
}

static int64_t serve_conn(int64_t sock) {
    int64_t c = salivo_aio_http_server(sock, 0);
    CHECK(c > 0, "server conn");
    int64_t ex;
    while ((ex = salivo_aio_http_next(c)) > 0) {
        if (salivo_aio_http_info(c, 0) == 2) salivo_aio_release(salivo_aio_spawn_owning((int64_t)(intptr_t)stream_task, ex));
        else stream_task(ex);
    }
    for (int i = 0; i < 2000 && salivo_aio_http_info(c, 1) > 0; i++) salivo_aio_sleep(1);
    salivo_aio_http_close(c);
    return 0;
}

static int64_t accept_loop(int64_t l) {
    int64_t s;
    while ((s = salivo_aio_tcp_accept(l)) > 0) salivo_aio_release(salivo_aio_spawn_owning((int64_t)(intptr_t)serve_conn, s));
    return 0;
}

static int64_t client(int proto) {
    int64_t s = salivo_aio_tcp_connect("127.0.0.1", g_port);
    CHECK(s > 0, "connect");
    int64_t c = salivo_aio_http_client(s, proto);
    CHECK(c > 0 && salivo_aio_http_authority(c, "localhost") == 0, "client conn");
    return c;
}

/* One exchange; returns the body as a new string. */
static char* fetch(int64_t c, const char* method, const char* target, const char* body, int chunked) {
    int64_t ex = salivo_aio_http_request(c, method, target);
    CHECK(ex > 0, "request");
    int64_t len = body ? (int64_t)strlen(body) : 0;
    CHECK(salivo_aio_http_send(ex, 0, chunked ? -1 : len) == 0, "send");
    if (body) {
        for (int64_t i = 0; i < len; i += 3) { /* several small writes: several chunks */
            int64_t n = len - i < 3 ? len - i : 3;
            CHECK(salivo_aio_http_write(ex, (int64_t)(intptr_t)(body + i), n) == 0, "write");
        }
        CHECK(salivo_aio_http_finish(ex) == 0, "finish");
    }
    CHECK(salivo_aio_http_response(ex) == 200, "status");
    char* buf = (char*)malloc(2 << 20); /* per call: workers run concurrently */
    int64_t got = 0, r;
    while ((r = salivo_aio_http_read(ex, (int64_t)(intptr_t)(buf + got), (int64_t)(2 << 20) - 1 - got)) > 0) got += r;
    if (r != SA_EEOF) fprintf(stderr, "read r=%lld got=%lld target=%s\n", (long long)r, (long long)got, target);
    CHECK(r == SA_EEOF, "body end");
    salivo_aio_http_free(ex);
    buf[got] = 0;
    return buf;
}

static int64_t g_conn2;
static int64_t h2_worker(int64_t i) {
    char t[32];
    snprintf(t, sizeof t, "/s%lld", (long long)i);
    char* r = fetch(g_conn2, "GET", t, NULL, 0);
    char want[48];
    snprintf(want, sizeof want, "%s 0", t);
    if (strcmp(r, want)) fprintf(stderr, "got [%s] want [%s]\n", r, want);
    CHECK(strcmp(r, want) == 0, "multiplexed stream");
    free(r);
    return 1;
}


/* ---- raw HTTP/2 peer: drives the real client through protocol edge cases ---- */
enum { RAW_UPPER_STATUS = 1, RAW_NEG_WINDOW, RAW_OOM, RAW_GOAWAY };
static int g_raw_mode;
static int64_t g_raw_port;
static volatile int g_raw_result; /* 1 = the peer observed the expected wire behaviour */
static int64_t g_raw_task, g_raw_listener;

typedef struct { int64_t s; unsigned char b[65536]; int have, pos; } RawConn;

static void raw_send(RawConn* r, int type, int flags, uint32_t sid, const unsigned char* p, uint32_t n) {
    unsigned char f[9 + 64];
    f[0] = (unsigned char)(n >> 16); f[1] = (unsigned char)(n >> 8); f[2] = (unsigned char)n;
    f[3] = (unsigned char)type; f[4] = (unsigned char)flags;
    f[5] = (unsigned char)(sid >> 24); f[6] = (unsigned char)(sid >> 16); f[7] = (unsigned char)(sid >> 8); f[8] = (unsigned char)sid;
    if (n) memcpy(f + 9, p, n);
    CHECK(salivo_aio_write(r->s, (int64_t)(intptr_t)f, 9 + n) >= 0, "raw write");
}

/* Next complete frame from the client (after the 24-byte preface); 0 at EOF */
static int raw_next(RawConn* r, int* type, int* flags, uint32_t* sid, unsigned char** p, uint32_t* n) {
    for (;;) {
        if (r->have - r->pos >= 9) {
            unsigned char* h = r->b + r->pos;
            uint32_t len = ((uint32_t)h[0] << 16) | ((uint32_t)h[1] << 8) | h[2];
            if (r->have - r->pos >= (int)(9 + len)) {
                *type = h[3]; *flags = h[4];
                *sid = (((uint32_t)h[5] << 24) | ((uint32_t)h[6] << 16) | ((uint32_t)h[7] << 8) | h[8]) & 0x7fffffffu;
                *p = h + 9; *n = len;
                r->pos += 9 + (int)len;
                return 1;
            }
        }
        if (r->pos) {
            memmove(r->b, r->b + r->pos, (size_t)(r->have - r->pos));
            r->have -= r->pos;
            r->pos = 0;
        }
        int64_t k = salivo_aio_read(r->s, (int64_t)(intptr_t)(r->b + r->have), (int64_t)sizeof r->b - r->have);
        if (k <= 0) return 0;
        r->have += (int)k;
    }
}

static const unsigned char STATUS_200 = 0x88; /* HPACK static index 8 */

static int64_t raw_peer(int64_t l) {
    static RawConn rc;
    RawConn* r = &rc;
    memset(r, 0, sizeof *r);
    r->s = salivo_aio_tcp_accept(l);
    CHECK(r->s > 0, "raw accept");
    while (r->have < 24) {
        int64_t k = salivo_aio_read(r->s, (int64_t)(intptr_t)(r->b + r->have), 24 - r->have);
        CHECK(k > 0, "raw preface");
        r->have += (int)k;
    }
    r->have = 0;
    raw_send(r, 4, 0, 0, NULL, 0); /* server SETTINGS */
    int type, flags, data_seen = 0, streams = 0;
    uint32_t sid, n;
    unsigned char* p;
    while (raw_next(r, &type, &flags, &sid, &p, &n)) {
        if (type == 4 && !(flags & 1)) raw_send(r, 4, 1, 0, NULL, 0); /* ACK client SETTINGS */
        if (g_raw_mode == RAW_UPPER_STATUS && type == 1) {
            static const unsigned char blk[] = {0x00, 7, ':', 'S', 'T', 'A', 'T', 'U', 'S', 3, '2', '0', '0'};
            raw_send(r, 1, 5, sid, blk, sizeof blk);
        }
        if (g_raw_mode == RAW_NEG_WINDOW && type == 0 && sid == 1) {
            if (n > 0 && !data_seen) {
                data_seen = 1;
                /* INITIAL_WINDOW_SIZE = 0: the stream window drops below zero (n bytes already sent) */
                static const unsigned char st[] = {0, 4, 0, 0, 0, 0};
                raw_send(r, 4, 0, 0, st, sizeof st);
            } else if (n == 0 && (flags & 1)) {
                g_raw_result = data_seen;
                raw_send(r, 1, 5, 1, &STATUS_200, 1);
            } else if (n > 0) {
                g_raw_result = 0; /* DATA after the window went negative would be a violation */
            }
        }
        if (g_raw_mode == RAW_OOM && type == 1) {
            raw_send(r, 1, 4, sid, &STATUS_200, 1);
            h_fault_deliver_oom = 1;
            raw_send(r, 0, 1, sid, (const unsigned char*)"hello", 5);
        }
        if (g_raw_mode == RAW_GOAWAY && type == 1) {
            streams++;
            raw_send(r, 1, 5, sid, &STATUS_200, 1);
        }
        if (g_raw_mode == RAW_GOAWAY && type == 7) {
            uint32_t last = (((uint32_t)p[0] << 24) | ((uint32_t)p[1] << 16) | ((uint32_t)p[2] << 8) | p[3]) & 0x7fffffffu;
            /* RFC 9113 6.8: last-stream-id counts streams initiated by the GOAWAY receiver (the server);
               a client with no server-initiated streams sends 0 even after opening streams 1 and 3 */
            g_raw_result = streams == 2 && last == 0 && n == 8;
        }
    }
    salivo_aio_close(r->s);
    return 0;
}

static int64_t raw_client(int mode) {
    g_raw_mode = mode;
    g_raw_result = 0;
    int64_t l = salivo_aio_tcp_listen("127.0.0.1", 0, 4);
    CHECK(l > 0, "raw listen");
    g_raw_port = salivo_aio_local_port(l);
    int64_t t = salivo_aio_spawn((int64_t)(intptr_t)raw_peer, l);
    int64_t s = salivo_aio_tcp_connect("127.0.0.1", g_raw_port);
    CHECK(s > 0, "raw connect");
    int64_t c = salivo_aio_http_client(s, 2);
    CHECK(c > 0 && salivo_aio_http_authority(c, "localhost") == 0, "raw client conn");
    g_raw_task = t;
    g_raw_listener = l;
    return c;
}

static void raw_done(int64_t c) {
    salivo_aio_http_close(c);
    salivo_aio_await(g_raw_task);
    salivo_aio_release(g_raw_task);
    salivo_aio_close(g_raw_listener);
}

/* ---- HTTP/1.1 raw peers ---- */
/* Answers the first request with a bare `205 Reset Content` (no framing headers) and the second with
   `200 ok` on the same connection: a client that treated 205 as close-delimited would never see it. */
static int64_t raw1_205_peer(int64_t l) {
    int64_t s = salivo_aio_tcp_accept(l);
    CHECK(s > 0, "raw1 accept");
    char b[4096];
    int have = 0, reqs = 0;
    while (reqs < 2) {
        int64_t k = salivo_aio_read(s, (int64_t)(intptr_t)(b + have), (int64_t)sizeof b - 1 - have);
        if (k <= 0) break;
        have += (int)k;
        b[have] = 0;
        char* end;
        while (reqs < 2 && (end = strstr(b, "\r\n\r\n")) != NULL) {
            int used = (int)(end + 4 - b);
            memmove(b, b + used, (size_t)(have - used) + 1);
            have -= used;
            reqs++;
            CHECK(salivo_aio_write_text(s, reqs == 1 ? "HTTP/1.1 205 Reset Content\r\n\r\n"
                                                     : "HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok") >= 0, "raw1 write");
        }
    }
    salivo_aio_close(s);
    return 0;
}

/* Sends raw text to the Salivo server and returns what it answers (first read) */
static char* raw1_exchange(const char* text) {
    int64_t s = salivo_aio_tcp_connect("127.0.0.1", g_port);
    CHECK(s > 0 && salivo_aio_write_text(s, text) >= 0, "raw1 exchange");
    static char out[4096];
    int64_t k = salivo_aio_read(s, (int64_t)(intptr_t)out, sizeof out - 1);
    out[k > 0 ? k : 0] = 0;
    salivo_aio_close(s);
    return out;
}

static int64_t root(int64_t arg) {
    int64_t l = salivo_aio_tcp_listen("127.0.0.1", 0, 64);
    CHECK(l > 0, "listen");
    g_port = salivo_aio_local_port(l);
    int64_t acc = salivo_aio_spawn((int64_t)(intptr_t)accept_loop, l);

    /* HTTP/1.1: keep-alive, chunked upload */
    int64_t c1 = client(1);
    for (int i = 0; i < 20; i++) {
        char* r = fetch(c1, "GET", "/k", NULL, 0);
        CHECK(strcmp(r, "/k 0") == 0, "keep-alive");
        free(r);
    }
    char* up = fetch(c1, "POST", "/up", "Wikipedia in chunks", 1);
    CHECK(strcmp(up, "/up 19") == 0, "chunked upload");
    free(up);
    salivo_aio_http_close(c1);
    printf("HTTP/1.1 keep-alive + chunked ok\n");

    /* HTTP/2: PING, 100 multiplexed streams, 1 MiB under flow control, RST_STREAM, GOAWAY */
    g_conn2 = client(2);
    CHECK(salivo_aio_http_ping(g_conn2) >= 0, "ping");
    int64_t tasks[100];
    for (int i = 0; i < 100; i++) tasks[i] = salivo_aio_spawn((int64_t)(intptr_t)h2_worker, i);
    for (int i = 0; i < 100; i++) {
        CHECK(salivo_aio_await(tasks[i]) == 0, "worker");
        salivo_aio_release(tasks[i]);
    }
    char* big = fetch(g_conn2, "GET", "/big", NULL, 0);
    free(big);
    int64_t ex = salivo_aio_http_request(g_conn2, "POST", "/hang");
    CHECK(salivo_aio_http_send(ex, 0, -1) == 0 && salivo_aio_http_write(ex, (int64_t)(intptr_t)"x", 1) == 0, "hang");
    salivo_aio_sleep(50);
    CHECK(salivo_aio_http_reset(ex, 8) == 0, "reset");
    salivo_aio_http_free(ex);
    salivo_aio_sleep(50);
    CHECK(salivo_aio_http_info(g_conn2, 1) == 0, "streams released");
    CHECK(salivo_aio_http_goaway(g_conn2, 0) == 0, "goaway");
    salivo_aio_http_close(g_conn2);
    printf("HTTP/2 ping + 100 streams + 1 MiB + RST_STREAM + GOAWAY ok\n");

    /* CONNECT round trip: only :method and :authority on the wire; the server sees the authority */
    int64_t cc = client(2);
    char* tunnel = fetch(cc, "CONNECT", "example.com:443", NULL, 0);
    CHECK(strcmp(tunnel, "example.com:443") == 0, "CONNECT round trip");
    free(tunnel);
    salivo_aio_http_close(cc);

    /* Uppercase pseudo-header in a response is malformed (RFC 9113 8.2.1) */
    int64_t rc = raw_client(RAW_UPPER_STATUS);
    int64_t rx = salivo_aio_http_request(rc, "GET", "/");
    CHECK(rx > 0 && salivo_aio_http_send(rx, 0, 0) == 0, "upper request");
    CHECK(salivo_aio_http_response(rx) < 0, "uppercase :STATUS rejected");
    salivo_aio_http_free(rx);
    raw_done(rc);

    /* Peer lowers INITIAL_WINDOW_SIZE below what was already sent: the stream window goes negative
       and an empty END_STREAM must still go out as a zero-length DATA frame */
    rc = raw_client(RAW_NEG_WINDOW);
    rx = salivo_aio_http_request(rc, "POST", "/neg");
    CHECK(rx > 0 && salivo_aio_http_send(rx, 0, -1) == 0, "neg request");
    CHECK(salivo_aio_http_write(rx, (int64_t)(intptr_t)"0123456789", 10) == 0, "neg body");
    salivo_aio_sleep(100);
    CHECK(salivo_aio_http_finish(rx) == 0, "empty END_STREAM with a negative window");
    CHECK(salivo_aio_http_response(rx) == 200 && g_raw_result, "zero-length END_STREAM on the wire");
    salivo_aio_http_free(rx);
    raw_done(rc);

    /* Body delivery out of memory: the stream fails visibly instead of losing DATA */
    rc = raw_client(RAW_OOM);
    rx = salivo_aio_http_request(rc, "GET", "/oom");
    CHECK(rx > 0 && salivo_aio_http_send(rx, 0, 0) == 0, "oom request");
    CHECK(salivo_aio_http_response(rx) == 200, "oom head");
    int64_t oom = salivo_aio_http_next_chunk(rx);
    CHECK(oom < 0 && oom != SA_EEOF, "OOM surfaces as an error, not an empty body");
    salivo_aio_http_free(rx);
    raw_done(rc);

    /* Client GOAWAY after opening streams 1 and 3 */
    rc = raw_client(RAW_GOAWAY);
    for (int i = 0; i < 2; i++) {
        rx = salivo_aio_http_request(rc, "GET", "/g");
        CHECK(rx > 0 && salivo_aio_http_send(rx, 0, 0) == 0 && salivo_aio_http_response(rx) == 200, "goaway stream");
        salivo_aio_http_free(rx);
    }
    CHECK(salivo_aio_http_goaway(rc, 0) == 0, "client goaway");
    salivo_aio_sleep(100);
    CHECK(g_raw_result, "client GOAWAY last-stream-id");
    raw_done(rc);
    printf("HTTP/2 CONNECT + uppercase pseudo-header + negative window + OOM + GOAWAY ok\n");

    /* Outbound names go out lowercase: the server's validator rejects any uppercase byte it receives */
    for (int proto = 1; proto <= 2; proto++) {
        int64_t hc = client(proto);
        int64_t hx = salivo_aio_http_request(hc, "GET", "/hdr");
        CHECK(hx > 0 && salivo_aio_http_add_header(hx, "X-Test", "hello") == 0 && salivo_aio_http_send(hx, 0, 0) == 0, "X-Test request");
        CHECK(salivo_aio_http_response(hx) == 200, "uppercase header name accepted after lowercasing");
        char hb[16];
        int64_t hn = salivo_aio_http_read(hx, (int64_t)(intptr_t)hb, sizeof hb);
        CHECK(hn == 5 && memcmp(hb, "hello", 5) == 0, "x-test value echoed");
        salivo_aio_http_free(hx);
        salivo_aio_http_close(hc);
    }

    /* 205 Reset Content carries no content: body suppressed by the server, keep-alive preserved */
    for (int proto = 1; proto <= 2; proto++) {
        int64_t rc5 = client(proto);
        for (int i = 0; i < 2; i++) {
            int64_t r5 = salivo_aio_http_request(rc5, "GET", "/205");
            CHECK(r5 > 0 && salivo_aio_http_send(r5, 0, 0) == 0 && salivo_aio_http_response(r5) == 205, "205 status");
            CHECK(salivo_aio_http_next_chunk(r5) == SA_EEOF, "205 has no content");
            salivo_aio_http_free(r5);
        }
        salivo_aio_http_close(rc5);
    }
    /* ...and a client does not wait for a close after a bare 205 */
    int64_t l5 = salivo_aio_tcp_listen("127.0.0.1", 0, 4);
    int64_t p5 = salivo_aio_local_port(l5);
    int64_t t5 = salivo_aio_spawn((int64_t)(intptr_t)raw1_205_peer, l5);
    int64_t s5 = salivo_aio_tcp_connect("127.0.0.1", p5);
    int64_t c5 = salivo_aio_http_client(s5, 1);
    CHECK(c5 > 0 && salivo_aio_http_authority(c5, "localhost") == 0, "205 client");
    int64_t x5 = salivo_aio_http_request(c5, "GET", "/a");
    CHECK(x5 > 0 && salivo_aio_http_send(x5, 0, 0) == 0 && salivo_aio_http_response(x5) == 205, "bare 205");
    CHECK(salivo_aio_http_next_chunk(x5) == SA_EEOF, "bare 205 ends without a close");
    salivo_aio_http_free(x5);
    char* after = fetch(c5, "GET", "/b", NULL, 0);
    CHECK(strcmp(after, "ok") == 0, "keep-alive after 205");
    free(after);
    salivo_aio_http_close(c5);
    salivo_aio_await(t5);
    salivo_aio_release(t5);
    salivo_aio_close(l5);

    /* CONNECT: HTTP/1.1 tunnels are declined (server 501, client unsupported); authority must be host:port */
    CHECK(strncmp(raw1_exchange("CONNECT example.com:443 HTTP/1.1\r\nhost: example.com:443\r\n\r\n"), "HTTP/1.1 501", 12) == 0,
          "HTTP/1.1 CONNECT answered 501");
    CHECK(strncmp(raw1_exchange("CONNECT example.com HTTP/1.1\r\nhost: example.com\r\n\r\n"), "HTTP/1.1 400", 12) == 0,
          "HTTP/1.1 CONNECT without a port is 400");
    int64_t h1c = client(1);
    CHECK(salivo_aio_http_request(h1c, "CONNECT", "example.com:443") == SA_EUNSUPPORTED, "HTTP/1.1 client CONNECT unsupported");
    salivo_aio_http_close(h1c);
    const char* bad[] = {"example.com", "example.com:", ":443", "example.com:abc", "example.com:999999", "example.com:0"};
    int64_t h2c = client(2);
    for (int i = 0; i < 6; i++)
        CHECK(salivo_aio_http_request(h2c, "CONNECT", bad[i]) == SA_EINVAL, "invalid CONNECT authority rejected");
    char* still = fetch(h2c, "CONNECT", "example.com:443", NULL, 0);
    CHECK(strcmp(still, "example.com:443") == 0, "connection unaffected by rejected CONNECT targets");
    free(still);
    salivo_aio_http_close(h2c);
    printf("lowercase header names + 205 no-content + CONNECT authority ok\n");

    salivo_aio_close(l);
    salivo_aio_await(acc);
    salivo_aio_release(acc);
    salivo_aio_sleep(300);
    return 42;
}

int main(void) {
    memset(g_body, 'x', sizeof g_body);
    int64_t rt = salivo_aio_create(4);
    CHECK(rt > 0 && salivo_aio_start(rt) == 0, "runtime");
    CHECK(salivo_aio_run(rt, (int64_t)(intptr_t)root, 0) == 0 && salivo_aio_last_value() == 42, "root");
    salivo_aio_shutdown(rt);
    CHECK(salivo_aio_join(rt, 10000) == 0, "join");
    CHECK(salivo_aio_stat(rt, 13) == 0, "scheduler violations");
    CHECK(salivo_aio_destroy(rt) == 0, "destroy without leaks");
    CHECK(salivo_aio_http_stat(HS_CONNS) == 0 && salivo_aio_http_stat(HS_EXCHANGES) == 0 && salivo_aio_http_stat(HS_SEG_LIVE) == 0,
          "no HTTP objects left");
    printf("NATIVE SMOKE OK\n");
    return 0;
}
