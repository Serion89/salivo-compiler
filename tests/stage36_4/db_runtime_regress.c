/* Native tests for salivo_db_runtime.c, run by scripts/stage36_4.py:
 *   clang -I crates/salivo_backend/src tests/stage36_4/db_runtime_regress.c crates/salivo_backend/src/sqlite3.c
 * Always: shutdown waiters, placeholder scanning, malformed MySQL integers, fake servers sending
 * malformed or no protocol, and the live suite on sqlite::memory:. SALIVO_DB_URLS (';'-separated)
 * adds PostgreSQL / MySQL servers to the live suite. Prints one "GATE <name> PASS|FAIL" per area. */
#include "../../crates/salivo_backend/src/salivo_db_runtime.c"
#ifdef _WIN32
#include <psapi.h>
#endif

int (*salivo_aio_offload_hook)(long long (*fn)(long long), long long arg, long long* out) = NULL;
void* salivo_rt_smalloc(long long n) { return malloc((size_t)n); }
/* SHA-256 (FIPS 180-4) for SCRAM; the program links salivo_task_runtime.c's copy */
static const uint32_t SK[64] = {
    0x428a2f98,0x71374491,0xb5c0fbcf,0xe9b5dba5,0x3956c25b,0x59f111f1,0x923f82a4,0xab1c5ed5,0xd807aa98,0x12835b01,0x243185be,0x550c7dc3,0x72be5d74,0x80deb1fe,0x9bdc06a7,0xc19bf174,
    0xe49b69c1,0xefbe4786,0x0fc19dc6,0x240ca1cc,0x2de92c6f,0x4a7484aa,0x5cb0a9dc,0x76f988da,0x983e5152,0xa831c66d,0xb00327c8,0xbf597fc7,0xc6e00bf3,0xd5a79147,0x06ca6351,0x14292967,
    0x27b70a85,0x2e1b2138,0x4d2c6dfc,0x53380d13,0x650a7354,0x766a0abb,0x81c2c92e,0x92722c85,0xa2bfe8a1,0xa81a664b,0xc24b8b70,0xc76c51a3,0xd192e819,0xd6990624,0xf40e3585,0x106aa070,
    0x19a4c116,0x1e376c08,0x2748774c,0x34b0bcb5,0x391c0cb3,0x4ed8aa4a,0x5b9cca4f,0x682e6ff3,0x748f82ee,0x78a5636f,0x84c87814,0x8cc70208,0x90befffa,0xa4506ceb,0xbef9a3f7,0xc67178f2 };
#define RR(x, n) ((x) >> (n) | (x) << (32 - (n)))
static void sha_block(SalivoSha256* c) {
    uint32_t w[64], v[8];
    for (int i = 0; i < 16; i++) w[i] = be32(c->data + 4 * i);
    for (int i = 16; i < 64; i++) w[i] = w[i - 16] + (RR(w[i - 15], 7) ^ RR(w[i - 15], 18) ^ (w[i - 15] >> 3)) + w[i - 7] + (RR(w[i - 2], 17) ^ RR(w[i - 2], 19) ^ (w[i - 2] >> 10));
    memcpy(v, c->state, sizeof v);
    for (int i = 0; i < 64; i++) {
        uint32_t t1 = v[7] + (RR(v[4], 6) ^ RR(v[4], 11) ^ RR(v[4], 25)) + ((v[4] & v[5]) ^ (~v[4] & v[6])) + SK[i] + w[i];
        uint32_t t2 = (RR(v[0], 2) ^ RR(v[0], 13) ^ RR(v[0], 22)) + ((v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]));
        memmove(v + 1, v, 7 * sizeof(uint32_t));
        v[4] += t1; v[0] = t1 + t2;
    }
    for (int i = 0; i < 8; i++) c->state[i] += v[i];
}
void salivo_sha256_init(SalivoSha256* c) {
    static const uint32_t h[8] = { 0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19 };
    memcpy(c->state, h, sizeof h); c->bitlen = 0; c->datalen = 0;
}
void salivo_sha256_update(SalivoSha256* c, const uint8_t* p, size_t n) {
    for (size_t i = 0; i < n; i++) { c->data[c->datalen++] = p[i]; if (c->datalen == 64) { sha_block(c); c->bitlen += 512; c->datalen = 0; } }
}
void salivo_sha256_final(SalivoSha256* c, uint8_t* out) {
    uint64_t bits = c->bitlen + (uint64_t)c->datalen * 8;
    uint8_t pad = 0x80;
    salivo_sha256_update(c, &pad, 1);
    pad = 0;
    while (c->datalen != 56) salivo_sha256_update(c, &pad, 1);
    for (int i = 7; i >= 0; i--) { uint8_t b = (uint8_t)(bits >> (8 * i)); salivo_sha256_update(c, &b, 1); }
    for (int i = 0; i < 8; i++) put_be32(out + 4 * i, c->state[i]);
}

static int fails, area_fails;
#define CHECK(cond, what) do { if (!(cond)) { printf("FAIL %s\n", what); fails++; area_fails++; } } while (0)
static void gate(const char* name) { printf("GATE %s %s\n", name, area_fails ? "FAIL" : "PASS"); area_fails = 0; }

/* ---- threads ---- */
typedef void (*job_fn)(void*);
typedef struct { job_fn fn; void* arg; } Job;
#ifdef _WIN32
typedef HANDLE thr;
static DWORD WINAPI thr_main(LPVOID j) { ((Job*)j)->fn(((Job*)j)->arg); return 0; }
static thr thr_start(Job* j) { return CreateThread(NULL, 0, thr_main, j, 0, NULL); }
static void thr_join(thr t) { WaitForSingleObject(t, INFINITE); CloseHandle(t); }
#else
typedef pthread_t thr;
static void* thr_main(void* j) { ((Job*)j)->fn(((Job*)j)->arg); return NULL; }
static thr thr_start(Job* j) { pthread_t t; pthread_create(&t, NULL, thr_main, j); return t; }
static void thr_join(thr t) { pthread_join(t, NULL); }
#endif

/* Private memory now (bytes) */
static long long mem_now(void) {
#ifdef _WIN32
    PROCESS_MEMORY_COUNTERS m;
    K32GetProcessMemoryInfo(GetCurrentProcess(), &m, sizeof m);
    return (long long)m.PagefileUsage;
#else
    long a = 0, b = 0;
    FILE* f = fopen("/proc/self/statm", "r");
    if (f) { if (fscanf(f, "%ld %ld", &a, &b) != 2) b = 0; fclose(f); }
    return (long long)b * sysconf(_SC_PAGESIZE);
#endif
}

/* ---- shutdown waiters ---- */
static long long g_pool, g_waiter_rc;
static void waiter(void* x) { (void)x; g_waiter_rc = salivo_db_acquire(g_pool); }
static void shutdown_race(void) {
    int bad = 0;
    for (int i = 0; i < 50; i++) {
        g_pool = salivo_db_pool_open("sqlite::memory:", 1, 5000);
        long long held = salivo_db_acquire(g_pool);
        Job j = { waiter, NULL };
        thr t = thr_start(&j);
        while (salivo_db_stat(g_pool, 5) < 1) sleep_ms(1); /* waiter is parked */
        salivo_db_pool_close(g_pool);
        salivo_db_release(held);
        thr_join(t);
        if (g_waiter_rc != -12) { bad++; if (g_waiter_rc > 0) salivo_db_release(g_waiter_rc); }
        CHECK(salivo_db_acquire(g_pool) < 0, "acquire after close fails");
    }
    printf("SHUTDOWN_RACE iterations=50 bad=%d\n", bad);
    CHECK(bad == 0, "waiter rejected with -12 after dbClose");
    gate("shutdown_waiters");
}

/* ---- placeholders and MySQL integers ---- */
static int placeholders(int driver, int no_backslash, const char* sql) {
    Conn c = {0};
    c.driver = driver; c.std_strings = 1; c.no_backslash = no_backslash;
    for (int n = 1; n < 4; n++) { /* n = 0 skips scanning */
        char params[16] = "";
        for (int i = 0; i < n; i++) strcat(params, "1:x");
        char* b = bind_params(&c, sql, params, n);
        if (b) { free(b); return n; }
    }
    return -1;
}
static void binder(void) {
    CHECK(placeholders(DRV_SQLITE, 0, "SELECT ? /* ? */") == 1, "block comment");
    CHECK(placeholders(DRV_SQLITE, 0, "SELECT ? -- ?\n, ?") == 2, "line comment");
    CHECK(placeholders(DRV_MYSQL, 0, "SELECT ? # ?\n") == 1, "mysql # comment");
    CHECK(placeholders(DRV_MYSQL, 0, "SELECT 1--?") == 1, "mysql -- needs a space");
    CHECK(placeholders(DRV_MYSQL, 0, "SELECT 'a\\'?', ?") == 1, "mysql backslash escape");
    CHECK(placeholders(DRV_MYSQL, 1, "SELECT 'a\\', ?") == 1, "mysql NO_BACKSLASH_ESCAPES");
    CHECK(placeholders(DRV_PG, 0, "SELECT E'a\\'?', ?") == 1, "pg E string");
    CHECK(placeholders(DRV_PG, 0, "SELECT 'a\\', ?") == 1, "pg standard string");
    CHECK(placeholders(DRV_PG, 0, "SELECT $$ ? $$, $t$ ?$$ $t$, ?") == 1, "pg dollar quotes");
    CHECK(placeholders(DRV_PG, 0, "SELECT /* /* ? */ ? */ ?") == 1, "pg nested comment");
    CHECK(placeholders(DRV_SQLITE, 0, "SELECT [a?], 'it''s ?', ?") == 1, "sqlite brackets and doubled quotes");
    gate("placeholders");
}
static void lenenc(void) {
    const uint8_t trunc[] = { 0xfc, 0x01 }, ff[] = { 0xff }, ok[] = { 0xfc, 0x01, 0x02 }, nul[] = { 0xfb };
    const uint8_t* p; int n;
    p = trunc; my_lenenc(&p, trunc + 2, &n); CHECK(n == -1, "truncated lenenc is malformed");
    p = ff; my_lenenc(&p, ff + 1, &n); CHECK(n == -1, "0xff lenenc is malformed");
    p = ok; CHECK(my_lenenc(&p, ok + 3, &n) == 0x0201 && n == 0, "2-byte lenenc");
    p = nul; my_lenenc(&p, nul + 1, &n); CHECK(n == 1, "NULL lenenc");
}

/* ---- fake servers ---------------------------------------------------------------------------- */
/* A scripted server for one connection: each step optionally waits for client bytes, then sends
 * bytes. After the script it holds the connection open until the client closes it. */
typedef struct { int wait; const uint8_t* data; size_t n; int hangup; } Step; /* hangup: close right after sending */
typedef struct { db_sock ls; const Step* steps; int nsteps; } Fake;
static void fake_main(void* x) {
    Fake* f = (Fake*)x;
    db_sock s = accept(f->ls, NULL, NULL);
    if (s == DB_BAD_SOCK) return;
    char buf[4096];
    for (int i = 0; i < f->nsteps; i++) {
        if (f->steps[i].wait && recv(s, buf, sizeof buf, 0) <= 0) break;
        if (f->steps[i].n) send(s, (const char*)f->steps[i].data, (int)f->steps[i].n, MSG_NOSIGNAL);
        if (f->steps[i].hangup) { db_closesock(s); return; }
    }
    while (recv(s, buf, sizeof buf, 0) > 0) {}
    db_closesock(s);
}
static int fake_listen(db_sock* ls) {
    net_init();
    *ls = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in a;
    memset(&a, 0, sizeof a);
    a.sin_family = AF_INET; a.sin_addr.s_addr = htonl(0x7f000001); a.sin_port = 0;
    socklen_t n = sizeof a;
    bind(*ls, (struct sockaddr*)&a, sizeof a);
    listen(*ls, 4);
    getsockname(*ls, (struct sockaddr*)&a, &n);
    return ntohs(a.sin_port);
}
/* Opens a pool against a fake server running steps; returns the pool-open result and, when the
 * pool opened, the result of running one query (in *qrc) and the connection error (in err) */
static long long fake_run(const char* scheme, const Step* steps, int nsteps, long long timeout_ms, long long* qrc, char* err) {
    Fake f;
    int port = fake_listen(&f.ls);
    f.steps = steps; f.nsteps = nsteps;
    Job j = { fake_main, &f };
    thr t = thr_start(&j);
    char url[128];
    snprintf(url, sizeof url, "%s://u:p@127.0.0.1:%d/db", scheme, port);
    long long pool = salivo_db_pool_open(url, 1, timeout_ms);
    *qrc = 0; err[0] = 0;
    if (pool > 0) {
        long long l = salivo_db_acquire(pool);
        *qrc = salivo_db_query(l, "SELECT 1", "", 0);
        char* e = salivo_db_error(l); snprintf(err, 256, "%s", e); free(e);
        if (*qrc > 0) salivo_db_result_free(*qrc);
        salivo_db_release(l);
        salivo_db_pool_close(pool);
    } else { char* e = salivo_db_error(0); snprintf(err, 256, "%s", e); free(e); }
    db_closesock(f.ls);
    thr_join(t);
    return pool;
}
static void fake_servers(void) {
    long long q; char err[256];
    /* PostgreSQL: AuthenticationOk, BackendKeyData, ReadyForQuery */
    static const uint8_t pg_hello[] = { 'R', 0, 0, 0, 8, 0, 0, 0, 0, 'K', 0, 0, 0, 12, 0, 0, 0, 7, 0, 0, 0, 9, 'Z', 0, 0, 0, 5, 'I' };
    static const uint8_t pg_name_unterminated[] = { 'T', 0, 0, 0, 9, 0, 1, 'a', 'b', 'c' };
    static const uint8_t pg_cell_too_long[] = { 'T', 0, 0, 0, 26, 0, 1, 'a', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                                                'D', 0, 0, 0, 12, 0, 1, 0, 0, 0, 16, 'a', 'b' };
    static const uint8_t pg_huge_len[] = { 'T', 0x7f, 0xff, 0xff, 0xff };
    static const uint8_t pg_row_short[] = { 'T', 0, 0, 0, 26, 0, 1, 'a', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                                            'D', 0, 0, 0, 6, 0, 1 };
    const uint8_t* pg_bad[] = { pg_name_unterminated, pg_cell_too_long, pg_huge_len, pg_row_short };
    size_t pg_bad_n[] = { sizeof pg_name_unterminated, sizeof pg_cell_too_long, sizeof pg_huge_len, sizeof pg_row_short };
    const char* pg_want[] = { "protocol error", "protocol error", "larger than 256 MiB", "protocol error" };
    for (int i = 0; i < 4; i++) {
        Step st[] = { { 1, pg_hello, sizeof pg_hello }, { 1, pg_bad[i], pg_bad_n[i] } };
        long long p = fake_run("postgres", st, 2, 2000, &q, err);
        char what[256]; snprintf(what, sizeof what, "malformed PostgreSQL reply %d fails the query (-3 %s), got %lld %s", i, pg_want[i], q, err);
        CHECK(p > 0 && q == -3 && strstr(err, pg_want[i]), what);
    }
    /* PostgreSQL that disconnects in the middle of a reply: connection lost, not a hang */
    {
        static const uint8_t half[] = { 'T', 0, 0, 0, 26, 0, 1, 'a' };
        Step st[] = { { 1, pg_hello, sizeof pg_hello, 0 }, { 1, half, sizeof half, 1 } };
        long long p = fake_run("postgres", st, 2, 2000, &q, err);
        CHECK(p > 0 && q == -3 && strstr(err, "connection lost"), "PostgreSQL disconnect mid-reply fails the query (-3 connection lost)");
    }
    /* PostgreSQL that accepts and never answers: the connect timeout bounds the handshake */
    {
        Step st[] = { { 1, NULL, 0 } };
        long long t0 = now_ms();
        long long p = fake_run("postgres", st, 1, 400, &q, err);
        long long ms = now_ms() - t0;
        printf("SILENT_PG open=%lld ms=%lld err=%s\n", p, ms, err);
        CHECK(p == -8 && ms < 2000, "silent PostgreSQL server: pool open fails within the connect timeout");
    }
    /* MySQL handshake (protocol 10, 4.1, plugin auth) */
    static const uint8_t my_hello[] = {
        71, 0, 0, 0, 10, '8', '.', '4', 0, 1, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 0, 0xff, 0xf7, 255, 2, 0, 0x0f, 0, 21,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 0,
        'm', 'y', 's', 'q', 'l', '_', 'n', 'a', 't', 'i', 'v', 'e', '_', 'p', 'a', 's', 's', 'w', 'o', 'r', 'd', 0 };
    static const uint8_t my_auth_ok[] = { 7, 0, 0, 2, 0, 0, 0, 2, 0, 0, 0 };
    static const uint8_t my_hello_short[] = { 5, 0, 0, 0, 10, '8', 0, 1, 0 };
    static const uint8_t my_coldef_bad[] = { 1, 0, 0, 1, 1, 2, 0, 0, 2, 0xfc, 5 };
    static const uint8_t my_row_bad[] = { 1, 0, 0, 1, 1, 9, 0, 0, 2, 3, 'd', 'e', 'f', 0, 0, 0, 1, 'a', 4, 0, 0, 3, 10, 'a', 'b', 'c' };
    static const uint8_t my_count_bad[] = { 1, 0, 0, 1, 0xfd };
    {
        Step st[] = { { 0, my_hello_short, sizeof my_hello_short } };
        long long p = fake_run("mysql", st, 1, 2000, &q, err);
        CHECK(p == -8 && strstr(err, "malformed"), "truncated MySQL handshake fails pool open as malformed");
    }
    {
        static const uint8_t half[] = { 9, 0, 0, 1, 1 };
        Step st[] = { { 0, my_hello, sizeof my_hello, 0 }, { 1, my_auth_ok, sizeof my_auth_ok, 0 }, { 1, half, sizeof half, 1 } };
        long long p = fake_run("mysql", st, 3, 2000, &q, err);
        CHECK(p > 0 && q == -3 && strstr(err, "connection lost"), "MySQL disconnect mid-reply fails the query (-3 connection lost)");
    }
    const uint8_t* my_bad[] = { my_coldef_bad, my_row_bad, my_count_bad };
    size_t my_bad_n[] = { sizeof my_coldef_bad, sizeof my_row_bad, sizeof my_count_bad };
    for (int i = 0; i < 3; i++) {
        Step st[] = { { 0, my_hello, sizeof my_hello }, { 1, my_auth_ok, sizeof my_auth_ok }, { 1, my_bad[i], my_bad_n[i] } };
        long long p = fake_run("mysql", st, 3, 2000, &q, err);
        char what[96]; snprintf(what, sizeof what, "malformed MySQL reply %d fails the query (-3 protocol error), got %lld %s", i, q, err);
        CHECK(p > 0 && q == -3 && strstr(err, "protocol error"), what);
    }
    {
        Step st[] = { { 0, my_hello, sizeof my_hello } }; /* never answers the auth packet */
        long long t0 = now_ms();
        long long p = fake_run("mysql", st, 1, 400, &q, err);
        CHECK(p == -8 && now_ms() - t0 < 2000, "silent MySQL server after the handshake: pool open fails within the connect timeout");
    }
    lenenc();
    uint8_t d[32];
    sha256((const uint8_t*)"abc", 3, d);
    CHECK(d[0] == 0xba && d[1] == 0x78 && d[31] == 0xad, "harness SHA-256 matches FIPS 180-4 'abc'");
    gate("malformed_protocol");
}

/* ---- live suite -------------------------------------------------------------------------------- */
static int g_drv;
static const char* rows_sql(int n) {
    static char q[512];
    if (g_drv == DRV_PG) snprintf(q, sizeof q, "SELECT g, repeat('x', 100) FROM generate_series(1, %d) g", n);
    else if (g_drv == DRV_MYSQL) snprintf(q, sizeof q, "WITH RECURSIVE t(g) AS (SELECT 1 UNION ALL SELECT g + 1 FROM t WHERE g < %d) SELECT g, REPEAT('x', 100) FROM t", n);
    else snprintf(q, sizeof q, "WITH RECURSIVE t(g) AS (SELECT 1 UNION ALL SELECT g + 1 FROM t WHERE g < %d) SELECT g, replace(hex(zeroblob(50)), '0', 'x') FROM t", n);
    return q;
}
static const char* sleep_sql(void) {
    return g_drv == DRV_PG ? "SELECT pg_sleep(5)" : g_drv == DRV_MYSQL ? "SELECT SLEEP(5)"
        : "WITH RECURSIVE t(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM t) SELECT count(*) FROM t";
}
static int select1_ok(long long lease) {
    long long r = salivo_db_query(lease, "SELECT 1", "", 0);
    if (r <= 0) return 0;
    char* v = salivo_db_text(r, 0, 0);
    int ok = !strcmp(v, "1");
    free(v);
    salivo_db_result_free(r);
    return ok;
}
static long long lease_on(long long pool) {
    long long l = salivo_db_acquire(pool);
    if (l > 0 && g_drv == DRV_MYSQL) salivo_db_result_free(salivo_db_query(l, "SET SESSION cte_max_recursion_depth = 10000000", "", 0));
    return l;
}
typedef struct { long long tok; int delay; } Canceller;
static void cancel_later(void* x) { Canceller* c = (Canceller*)x; sleep_ms(c->delay); salivo_db_token_cancel(c->tok); }
typedef struct { long long lease, rc, ms; const char* sql; } Runner;
static void run_query(void* x) { Runner* r = (Runner*)x; long long t0 = now_ms(); r->rc = salivo_db_query(r->lease, r->sql, "", 0); r->ms = now_ms() - t0; }

static void live(const char* url) {
    char what[160];
    long long pool = salivo_db_pool_open(url, 2, 5000);
    printf("LIVE %s pool=%lld\n", url[0] == 's' ? url : (strchr(url, '@') ? strchr(url, '@') + 1 : url), pool);
    CHECK(pool > 0, "live pool opens");
    if (pool <= 0) { gate("live_pool_open"); return; }
    g_drv = (int)salivo_db_driver(pool);
    const int N = 300000;

    /* streaming: bounded memory, every row in order, then the connection is free again */
    long long l = lease_on(pool);
    long long base = mem_now(), peak = base, got = 0, last = 0;
    long long h = salivo_db_stream(l, rows_sql(N), "", 0, 0);
    snprintf(what, sizeof what, "stream opens (%lld)", h);
    CHECK(h > 0, what);
    CHECK(salivo_db_query(l, "SELECT 1", "", 0) == -13, "a lease with an open stream refuses other statements");
    long long k;
    while (h > 0 && (k = salivo_db_next(h)) == 1) {
        got++;
        if (got % 5000 == 0) { long long m = mem_now(); if (m > peak) peak = m; }
        char* v = salivo_db_text(h, 0, 0); last = atoll(v); free(v);
    }
    printf("STREAM rows=%lld last=%lld mem_growth=%lldKB\n", got, last, (peak - base) / 1024);
    snprintf(what, sizeof what, "stream returns all %d rows in order (got %lld, last %lld)", N, got, last);
    CHECK(got == N && last == N, what);
    CHECK(peak - base < 8 * 1024 * 1024, "stream memory stays bounded (< 8 MiB growth for ~33 MiB of rows)");
    CHECK(salivo_db_rows(h) == 0 && salivo_db_next(h) == 0, "ended stream stays at its end");
    salivo_db_result_free(h);
    CHECK(select1_ok(l), "connection usable after a full stream");
    /* control: the buffered API on the same rows does grow, so the bound above means something */
    long long b0 = mem_now();
    long long br = salivo_db_query(l, rows_sql(N), "", 0);
    long long growth = mem_now() - b0;
    printf("BUFFERED rows=%lld mem_growth=%lldKB\n", salivo_db_rows(br), growth / 1024);
    CHECK(br > 0 && salivo_db_rows(br) == N && growth > 3 * (peak - base) + 16 * 1024 * 1024, "buffered control grows with the result");
    salivo_db_result_free(br);
    gate("stream_bounded");

    /* early close: freeing a half-read stream stops the statement and frees the connection */
    h = salivo_db_stream(l, rows_sql(5000000), "", 0, 0);
    for (int i = 0; i < 10 && h > 0; i++) salivo_db_next(h);
    long long t0 = now_ms();
    salivo_db_result_free(h);
    long long ms = now_ms() - t0;
    printf("EARLY_CLOSE ms=%lld\n", ms);
    CHECK(ms < 5000, "early close of a 5M-row stream is quick (server-side cancel)");
    CHECK(select1_ok(l), "connection usable after an early close");
    /* releasing a lease with an open stream ends the stream first */
    h = salivo_db_stream(l, rows_sql(100000), "", 0, 0);
    salivo_db_next(h);
    salivo_db_release(l);
    CHECK(salivo_db_next(h) == 0 && salivo_db_rows(h) == 0, "stream ended by its lease's release reports the end");
    salivo_db_result_free(h);
    l = lease_on(pool);
    CHECK(select1_ok(l), "pooled connection usable after a release that ended a stream");
    gate("stream_close");

    /* query timeout: the statement stops server-side, the connection stays usable */
    salivo_db_set_limit(pool, 1, 300);
    t0 = now_ms();
    long long r = salivo_db_query(l, sleep_sql(), "", 0);
    ms = now_ms() - t0;
    printf("QUERY_TIMEOUT rc=%lld ms=%lld\n", r, ms);
    CHECK(r == -15 && ms < 2500, "query timeout returns -15 promptly");
    CHECK(select1_ok(l), "connection usable after a query timeout");
    salivo_db_set_limit(pool, 1, 0);
    gate("query_timeout");

    /* query cancellation from another thread, a pre-cancelled token, and a stream cancel */
    long long tok = salivo_db_token_new();
    Canceller cc = { tok, 200 };
    Job cj = { cancel_later, &cc };
    thr ct = thr_start(&cj);
    t0 = now_ms();
    r = salivo_db_query_with(l, sleep_sql(), "", 0, tok);
    ms = now_ms() - t0;
    thr_join(ct);
    printf("QUERY_CANCEL rc=%lld ms=%lld\n", r, ms);
    CHECK(r == -14 && ms < 2500, "token cancels a running query (-14)");
    CHECK(select1_ok(l), "connection usable after a cancelled query");
    CHECK(salivo_db_query_with(l, "SELECT 1", "", 0, tok) == -14, "an already-cancelled token stops the next statement");
    salivo_db_token_free(tok);
    tok = salivo_db_token_new();
    h = salivo_db_stream(l, rows_sql(5000000), "", 0, tok);
    salivo_db_next(h);
    salivo_db_token_cancel(tok);
    t0 = now_ms();
    k = 1;
    while (k == 1) k = salivo_db_next(h);
    printf("STREAM_CANCEL rc=%lld ms=%lld\n", k, now_ms() - t0);
    CHECK(k == -14 && now_ms() - t0 < 5000, "token cancels a running stream (-14)");
    salivo_db_result_free(h);
    salivo_db_token_free(tok);
    CHECK(select1_ok(l), "connection usable after a cancelled stream");
    gate("query_cancel");

    /* acquisition cancellation: a parked checkout gives up when its token is cancelled */
    long long l2 = salivo_db_acquire(pool); /* both connections out */
    tok = salivo_db_token_new();
    cc.tok = tok;
    ct = thr_start(&cj);
    t0 = now_ms();
    r = salivo_db_acquire_with(pool, tok);
    ms = now_ms() - t0;
    thr_join(ct);
    printf("ACQUIRE_CANCEL rc=%lld ms=%lld\n", r, ms);
    CHECK(r == -14 && ms < 1500, "token cancels a parked checkout (-14)");
    salivo_db_token_free(tok);
    salivo_db_release(l2);
    gate("acquire_cancel");

    /* idle timeout and lifetime */
    salivo_db_release(l);
    long long open0 = salivo_db_stat(pool, 0);
    salivo_db_set_limit(pool, 2, 200);
    sleep_ms(800);
    printf("IDLE open before=%lld after=%lld expired=%lld\n", open0, salivo_db_stat(pool, 0), salivo_db_stat(pool, 10));
    CHECK(open0 > 0 && salivo_db_stat(pool, 0) == 0 && salivo_db_stat(pool, 10) >= open0, "idle connections close after the idle timeout (no checkout needed)");
    salivo_db_set_limit(pool, 2, 0);
    salivo_db_set_limit(pool, 3, 300);
    l = lease_on(pool);
    long long exp0 = salivo_db_stat(pool, 10);
    sleep_ms(500);
    CHECK(select1_ok(l), "a connection past its lifetime finishes its lease");
    salivo_db_release(l);
    CHECK(salivo_db_stat(pool, 10) == exp0 + 1 && salivo_db_stat(pool, 0) == 0, "a connection past its lifetime closes on release");
    salivo_db_set_limit(pool, 3, 0);
    CHECK(salivo_db_set_limit(pool, 0, 0) == -7 && salivo_db_set_limit(pool, 4, 1) == -7, "invalid limits rejected");
    gate("expiry");

    /* shutdown timeout: closeWait cancels what still runs after the timeout */
    l = lease_on(pool);
    Runner run = { l, 0, 0, sleep_sql() };
    Job rj = { run_query, &run };
    thr rt = thr_start(&rj);
    sleep_ms(100);
    t0 = now_ms();
    r = salivo_db_pool_close_wait(pool, 300);
    ms = now_ms() - t0;
    thr_join(rt);
    printf("CLOSE_WAIT rc=%lld ms=%lld running_query_rc=%lld after=%lldms\n", r, ms, run.rc, run.ms);
    CHECK(r == -4 && ms >= 250 && ms < 1500, "closeWait times out with a lease out (-4)");
    CHECK(run.rc == -14 && run.ms < 3000, "closeWait cancels the running statement");
    CHECK(salivo_db_query(l, "SELECT 1", "", 0) == -14, "statements on a lease of a timed-out shutdown are refused");
    CHECK(salivo_db_acquire(pool) == -12, "checkout after shutdown fails (-12)");
    salivo_db_release(l);
    CHECK(salivo_db_acquire(pool) == -10, "pool slot gone once the last lease is back");
    long long p2 = salivo_db_pool_open(url, 1, 5000);
    l = salivo_db_acquire(p2);
    salivo_db_release(l);
    CHECK(salivo_db_pool_close_wait(p2, 1000) == 0, "closeWait with every lease back drains (0)");
    gate("shutdown_timeout");
}

int main(void) {
    shutdown_race();
    binder();
    fake_servers();
    live("sqlite::memory:");
    const char* urls = getenv("SALIVO_DB_URLS");
    if (urls) {
        char buf[2048];
        snprintf(buf, sizeof buf, "%s", urls);
        for (char* u = strtok(buf, ";"); u; u = strtok(NULL, ";")) live(u);
    }
    printf(fails ? "REGRESS FAIL %d\n" : "REGRESS OK\n", fails);
    return fails != 0;
}
