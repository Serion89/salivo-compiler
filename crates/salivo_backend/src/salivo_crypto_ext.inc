/* SPDX-License-Identifier: FSL-1.1-ALv2 */
/* The C half of salivo.std.secret, cipher, kdf, sign: what the Salivo modules call (salivo_c_*), on top of
 *   salivo_hacl.inc     SHA-384, SHA-512, ChaCha20-Poly1305, X25519, Ed25519, P-256 (HACL*, formally verified)
 *   salivo_argon2.inc   Argon2id (the reference implementation)
 *   salivo_aesgcm.inc   AES and GHASH in constant time (BoringSSL)
 *   the SHA-256 of salivo_task_runtime.c (with SHA-NI)
 * Written here, and therefore not reviewed by anybody else: HMAC, HKDF, PBKDF2, the GCM mode around AES and GHASH, its fast
 * path for AES-NI with PCLMULQDQ, and the nonce of an ECDSA signature (RFC 6979). Tests: runtime_feat/crypto_*.sal (RFC, NIST
 * and Wycheproof vectors) and scripts/crypto_interop.py (random input against OpenSSL).
 *
 * No branch and no address in this file depends on a secret: lengths, algorithm numbers and the result of a comparison do.
 * Every address and length is a long long. 0 is success; -1 a tag, key, point or signature that is not valid; -2 a length
 * that is not allowed; -3 out of memory. Secrets on the stack are cleared before a function returns.
 * Included by salivo_task_runtime.c for Stage 3 programs only (clang, 64 bit). */

#define SCX_P(a) ((uint8_t*)(uintptr_t)(a))
#define SCX_OK 0
#define SCX_BAD (-1)
#define SCX_LEN (-2)
#define SCX_MEM (-3)

/* Zeroes n bytes; the empty asm reads the memory, so no compiler may drop the stores */
static void scx_wipe(void* p, size_t n) {
    if (n == 0) return;
    memset(p, 0, n);
    __asm__ __volatile__("" : : "r"(p) : "memory");
}
void salivo_c_wipe(long long p, long long n) {
    if (p != 0 && n > 0) scx_wipe(SCX_P(p), (size_t)n);
}

/* 1 when the n bytes at a and b are equal; always reads all of them */
static int scx_equal(const uint8_t* a, const uint8_t* b, size_t n) {
    uint32_t d = 0;
    for (size_t i = 0; i < n; i++) d |= (uint32_t)(a[i] ^ b[i]);
    return (int)(1 & ((d - 1) >> 8));
}
long long salivo_c_equal(long long a, long long b, long long n) { return scx_equal(SCX_P(a), SCX_P(b), (size_t)n); }

/* ---- hashes: 1 SHA-256, 2 SHA-384, 3 SHA-512 ------------------------------------------------------------------------ */

typedef struct {
    int alg;
    SalivoSha256 s256;
    uint64_t st[8];
    uint8_t buf[128];
    uint64_t n;
} ScxHash;

static size_t scx_digest_len(int alg) { return alg == 1 ? 32 : alg == 2 ? 48 : 64; }
static size_t scx_block_len(int alg) { return alg == 1 ? 64 : 128; }

static void scx_hash_init(ScxHash* h, int alg) {
    h->alg = alg;
    h->n = 0;
    if (alg == 1) salivo_sha256_init(&h->s256);
    else if (alg == 2) salivo_hacl_Hash_SHA2_sha384_init(h->st);
    else salivo_hacl_Hash_SHA2_sha512_init(h->st);
}

static void scx_hash_update(ScxHash* h, const uint8_t* p, size_t n) {
    if (n == 0) return;
    if (h->alg == 1) { salivo_sha256_update(&h->s256, p, n); return; }
    size_t have = (size_t)(h->n & 127);
    h->n += n;
    if (have > 0) {
        size_t take = 128 - have;
        if (take > n) take = n;
        memcpy(h->buf + have, p, take);
        p += take;
        n -= take;
        if (have + take < 128) return;
        salivo_hacl_Hash_SHA2_sha512_update_nblocks(128, h->buf, h->st);
    }
    while (n >= 128) {
        size_t part = n & ~(size_t)127;
        if (part > 0x40000000) part = 0x40000000; /* the length parameter has 32 bits */
        salivo_hacl_Hash_SHA2_sha512_update_nblocks((uint32_t)part, (uint8_t*)p, h->st);
        p += part;
        n -= part;
    }
    if (n > 0) memcpy(h->buf, p, n);
}

static void scx_hash_final(ScxHash* h, uint8_t* out) {
    if (h->alg == 1) { salivo_sha256_final(&h->s256, out); return; }
    salivo_hacl_Hash_SHA2_sha512_update_last((FStar_UInt128_uint128)h->n, (uint32_t)(h->n & 127), h->buf, h->st);
    if (h->alg == 2) salivo_hacl_Hash_SHA2_sha384_finish(h->st, out);
    else salivo_hacl_Hash_SHA2_sha512_finish(h->st, out);
}

long long salivo_c_hash(long long alg, long long p, long long n, long long out) {
    if (alg < 1 || alg > 3 || n < 0) return SCX_LEN;
    ScxHash h;
    scx_hash_init(&h, (int)alg);
    scx_hash_update(&h, SCX_P(p), (size_t)n);
    scx_hash_final(&h, SCX_P(out));
    scx_wipe(&h, sizeof h);
    return SCX_OK;
}

/* ---- HMAC (RFC 2104) ------------------------------------------------------------------------------------------------- */

typedef struct { ScxHash in, out; } ScxHmac;

static void scx_hmac_init(ScxHmac* m, int alg, const uint8_t* key, size_t n) {
    uint8_t k[128], pad[128];
    size_t b = scx_block_len(alg);
    memset(k, 0, sizeof k);
    if (n > b) {
        scx_hash_init(&m->in, alg);
        scx_hash_update(&m->in, key, n);
        scx_hash_final(&m->in, k);
    } else if (n > 0) {
        memcpy(k, key, n);
    }
    for (size_t i = 0; i < b; i++) pad[i] = k[i] ^ 0x36;
    scx_hash_init(&m->in, alg);
    scx_hash_update(&m->in, pad, b);
    for (size_t i = 0; i < b; i++) pad[i] = k[i] ^ 0x5c;
    scx_hash_init(&m->out, alg);
    scx_hash_update(&m->out, pad, b);
    scx_wipe(k, sizeof k);
    scx_wipe(pad, sizeof pad);
}

static void scx_hmac_final(ScxHmac* m, uint8_t* out) {
    size_t d = scx_digest_len(m->in.alg);
    uint8_t t[64];
    scx_hash_final(&m->in, t);
    scx_hash_update(&m->out, t, d);
    scx_hash_final(&m->out, out);
    scx_wipe(t, sizeof t);
}

static void scx_hmac(int alg, const uint8_t* key, size_t kn, const uint8_t* p, size_t n, uint8_t* out) {
    ScxHmac m;
    scx_hmac_init(&m, alg, key, kn);
    scx_hash_update(&m.in, p, n);
    scx_hmac_final(&m, out);
    scx_wipe(&m, sizeof m);
}

long long salivo_c_hmac(long long alg, long long key, long long kn, long long p, long long n, long long out) {
    if (alg < 1 || alg > 3 || kn < 0 || n < 0) return SCX_LEN;
    scx_hmac((int)alg, SCX_P(key), (size_t)kn, SCX_P(p), (size_t)n, SCX_P(out));
    return SCX_OK;
}

/* ---- HKDF (RFC 5869) and PBKDF2 (RFC 8018) --------------------------------------------------------------------------- */

long long salivo_c_hkdf_expand(long long alg, long long prk, long long pn, long long info, long long in, long long out, long long on) {
    if (alg < 1 || alg > 3) return SCX_LEN;
    size_t d = scx_digest_len((int)alg);
    if (pn < (long long)d || in < 0 || on < 1 || on > (long long)(255 * d)) return SCX_LEN;
    ScxHmac base, m;
    uint8_t t[64];
    scx_hmac_init(&base, (int)alg, SCX_P(prk), (size_t)pn);
    size_t done = 0, left = (size_t)on;
    for (uint8_t i = 1; left > 0; i++) {
        m = base;
        if (i > 1) scx_hash_update(&m.in, t, d);
        scx_hash_update(&m.in, SCX_P(info), (size_t)in);
        scx_hash_update(&m.in, &i, 1);
        scx_hmac_final(&m, t);
        size_t part = left < d ? left : d;
        memcpy(SCX_P(out) + done, t, part);
        done += part;
        left -= part;
    }
    scx_wipe(&base, sizeof base);
    scx_wipe(&m, sizeof m);
    scx_wipe(t, sizeof t);
    return SCX_OK;
}

long long salivo_c_pbkdf2(long long alg, long long pw, long long pn, long long salt, long long sn, long long rounds, long long out, long long on) {
    if (alg < 1 || alg > 3 || pn < 0 || sn < 0 || rounds < 1 || on < 1) return SCX_LEN;
    size_t d = scx_digest_len((int)alg);
    if ((unsigned long long)on / d >= 0xffffffffull) return SCX_LEN;
    ScxHmac base, m;
    uint8_t u[64], t[64];
    scx_hmac_init(&base, (int)alg, SCX_P(pw), (size_t)pn);
    size_t done = 0, left = (size_t)on;
    for (uint32_t i = 1; left > 0; i++) {
        uint8_t be[4] = { (uint8_t)(i >> 24), (uint8_t)(i >> 16), (uint8_t)(i >> 8), (uint8_t)i };
        m = base;
        scx_hash_update(&m.in, SCX_P(salt), (size_t)sn);
        scx_hash_update(&m.in, be, 4);
        scx_hmac_final(&m, u);
        memcpy(t, u, d);
        for (long long r = 1; r < rounds; r++) {
            m = base;
            scx_hash_update(&m.in, u, d);
            scx_hmac_final(&m, u);
            for (size_t k = 0; k < d; k++) t[k] ^= u[k];
        }
        size_t part = left < d ? left : d;
        memcpy(SCX_P(out) + done, t, part);
        done += part;
        left -= part;
    }
    scx_wipe(&base, sizeof base);
    scx_wipe(&m, sizeof m);
    scx_wipe(u, sizeof u);
    scx_wipe(t, sizeof t);
    return SCX_OK;
}

/* ---- Argon2id (RFC 9106) --------------------------------------------------------------------------------------------- */

/* args: password, its length, salt, its length, secret, its length, additional data, its length, KiB, passes, lanes */
long long salivo_c_argon2id(long long args, long long out, long long on) {
    const long long* a = (const long long*)(uintptr_t)args;
    for (int i = 1; i < 8; i += 2) if (a[i] < 0 || a[i] > 0xffffffffll) return SCX_LEN;
    for (int i = 8; i < 11; i++) if (a[i] < 1 || a[i] > 0xffffffffll) return SCX_LEN;
    if (on < 4 || on > 0xffffffffll || a[3] < 8 || a[10] > 0xffffff || a[8] < 8 * a[10]) return SCX_LEN;
    argon2_context c;
    memset(&c, 0, sizeof c);
    c.out = SCX_P(out);
    c.outlen = (uint32_t)on;
    c.pwd = SCX_P(a[0]);
    c.pwdlen = (uint32_t)a[1];
    c.salt = SCX_P(a[2]);
    c.saltlen = (uint32_t)a[3];
    c.secret = a[5] > 0 ? SCX_P(a[4]) : NULL;
    c.secretlen = (uint32_t)a[5];
    c.ad = a[7] > 0 ? SCX_P(a[6]) : NULL;
    c.adlen = (uint32_t)a[7];
    c.m_cost = (uint32_t)a[8];
    c.t_cost = (uint32_t)a[9];
    c.lanes = (uint32_t)a[10];
    c.threads = 1;
    c.version = ARGON2_VERSION_13;
    int r = salivo_argon2_ctx(&c, Argon2_id);
    if (r == ARGON2_OK) return SCX_OK;
    return r == ARGON2_MEMORY_ALLOCATION_ERROR ? SCX_MEM : SCX_LEN;
}

/* ---- AES-GCM (NIST SP 800-38D), 12-byte nonces, 16-byte tags ---------------------------------------------------------- */

typedef struct {
    SalivoAesKey soft;
    SalivoU128 h[16];
    uint8_t rk[240]; /* the round keys in the standard byte order, for AES-NI */
    int rounds;
    int ni;
} ScxGcm;

#if defined(__x86_64__) || defined(_M_X64)
#define SCX_NI __attribute__((target("aes,pclmul,ssse3"))) static
#define SCX_LOAD(p) _mm_loadu_si128((const __m128i*)(p))
#define SCX_STORE(p, v) _mm_storeu_si128((__m128i*)(p), (v))
#define SCX_SWAP(v) SNI_SHUF8((v), _mm_set_epi64x(0x0001020304050607LL, 0x08090a0b0c0d0e0fLL))

static int scx_cpu(void) { /* AES, PCLMULQDQ and SSSE3; a race only repeats the probe */
    static int state = -1;
    if (state < 0) {
        unsigned a, b, c, d;
        state = __get_cpuid(1, &a, &b, &c, &d) && ((c >> 25) & 1) && ((c >> 1) & 1) && ((c >> 9) & 1);
#ifdef SALIVO_TEST_HOOKS
        if (getenv("SALIVO_CRYPTO_PORTABLE")) state = 0;
#endif
    }
    return state;
}

/* FIPS 197 key expansion; the S-box of a word comes from the instruction, so there is no table */
SCX_NI uint32_t scx_ni_subword(uint32_t w, int rot) {
    __m128i r = _mm_aeskeygenassist_si128(_mm_set_epi32(0, 0, (int)w, 0), 0);
    return (uint32_t)_mm_cvtsi128_si32(rot ? _mm_srli_si128(r, 4) : r);
}
static void scx_ni_expand(const uint8_t* key, int nk, int rounds, uint8_t* rk) {
    uint32_t w[60], rcon = 1;
    memcpy(w, key, (size_t)nk * 4);
    for (int i = nk; i < 4 * (rounds + 1); i++) {
        uint32_t t = w[i - 1];
        if (i % nk == 0) {
            t = scx_ni_subword(t, 1) ^ rcon;
            rcon = (rcon << 1) ^ ((rcon >> 7) * 0x11b);
        } else if (nk > 6 && i % nk == 4) {
            t = scx_ni_subword(t, 0);
        }
        w[i] = w[i - nk] ^ t;
    }
    memcpy(rk, w, (size_t)(rounds + 1) * 16);
    scx_wipe(w, sizeof w);
}

SCX_NI void scx_ni_ctr(const ScxGcm* g, const uint8_t* in, uint8_t* out, size_t blocks, const uint8_t iv[16]) {
    __m128i k[15];
    int r = g->rounds;
    for (int i = 0; i <= r; i++) k[i] = SCX_LOAD(g->rk + 16 * i);
    uint32_t ctr = salivo_boring_load_u32_be(iv + 12);
    uint8_t cb[16];
    memcpy(cb, iv, 16);
    while (blocks > 0) {
        size_t todo = blocks < 8 ? blocks : 8;
        __m128i b[8];
        for (size_t i = 0; i < todo; i++) {
            salivo_boring_store_u32_be(cb + 12, ctr++);
            b[i] = _mm_xor_si128(SCX_LOAD(cb), k[0]);
        }
        for (int j = 1; j < r; j++) for (size_t i = 0; i < todo; i++) b[i] = _mm_aesenc_si128(b[i], k[j]);
        for (size_t i = 0; i < todo; i++) SCX_STORE(out + 16 * i, _mm_xor_si128(SCX_LOAD(in + 16 * i), _mm_aesenclast_si128(b[i], k[r])));
        in += 16 * todo;
        out += 16 * todo;
        blocks -= todo;
    }
    scx_wipe(k, sizeof k);
}

/* lo, hi, mid ^= the three partial products of a and b (schoolbook, carry-less) */
#define SCX_MULADD(lo, hi, mid, a, b) do { \
        __m128i a_ = (a), b_ = (b); \
        lo = _mm_xor_si128(lo, _mm_clmulepi64_si128(a_, b_, 0x00)); \
        hi = _mm_xor_si128(hi, _mm_clmulepi64_si128(a_, b_, 0x11)); \
        mid = _mm_xor_si128(mid, _mm_xor_si128(_mm_clmulepi64_si128(a_, b_, 0x01), _mm_clmulepi64_si128(a_, b_, 0x10))); \
    } while (0)

/* The 256-bit product times x^-128 modulo x^128 + x^127 + x^126 + x^121 + 1 (POLYVAL, RFC 8452): two folds */
SCX_NI __m128i scx_ni_reduce(__m128i lo, __m128i hi, __m128i mid) {
    const __m128i poly = _mm_set_epi64x((long long)0xc200000000000000ULL, 1);
    lo = _mm_xor_si128(lo, _mm_slli_si128(mid, 8));
    hi = _mm_xor_si128(hi, _mm_srli_si128(mid, 8));
    for (int i = 0; i < 2; i++) lo = _mm_xor_si128(_mm_shuffle_epi32(lo, 78), _mm_clmulepi64_si128(lo, poly, 0x10));
    return _mm_xor_si128(hi, lo);
}

/* h[0] is H times x (gcm_init_nohw); h[1] to h[3] become its powers 2 to 4 */
SCX_NI void scx_ni_powers(ScxGcm* g) {
    __m128i h = _mm_set_epi64x((long long)g->h[0].hi, (long long)g->h[0].lo), p = h;
    for (int i = 1; i < 4; i++) {
        __m128i lo = _mm_setzero_si128(), hi = lo, mid = lo;
        SCX_MULADD(lo, hi, mid, p, h);
        p = scx_ni_reduce(lo, hi, mid);
        uint64_t w[2];
        SCX_STORE(w, p);
        g->h[i].lo = w[0];
        g->h[i].hi = w[1];
    }
}

SCX_NI void scx_ni_ghash(const ScxGcm* g, uint8_t x[16], const uint8_t* p, size_t n) {
    __m128i h[4], y = SCX_SWAP(SCX_LOAD(x));
    for (int i = 0; i < 4; i++) h[i] = _mm_set_epi64x((long long)g->h[i].hi, (long long)g->h[i].lo);
    while (n >= 16) {
        int k = n >= 64 ? 4 : 1;
        __m128i lo = _mm_setzero_si128(), hi = lo, mid = lo;
        for (int i = 0; i < k; i++) {
            __m128i d = SCX_SWAP(SCX_LOAD(p + 16 * i));
            if (i == 0) d = _mm_xor_si128(d, y);
            SCX_MULADD(lo, hi, mid, d, h[k - 1 - i]);
        }
        y = scx_ni_reduce(lo, hi, mid);
        p += 16 * k;
        n -= (size_t)(16 * k);
    }
    SCX_STORE(x, SCX_SWAP(y));
}
#endif

static void scx_gcm_ctr(const ScxGcm* g, const uint8_t* in, uint8_t* out, size_t blocks, const uint8_t iv[16]) {
#ifdef SCX_NI
    if (g->ni) { scx_ni_ctr(g, in, out, blocks, iv); return; }
#endif
    aes_nohw_ctr32_encrypt_blocks(in, out, blocks, &g->soft, iv);
}

/* Hashes n bytes, the last block filled up with zeros */
static void scx_gcm_hash(const ScxGcm* g, uint8_t x[16], const uint8_t* p, size_t n) {
    size_t whole = n & ~(size_t)15;
    if (whole > 0) {
#ifdef SCX_NI
        if (g->ni) scx_ni_ghash(g, x, p, whole); else
#endif
        gcm_ghash_nohw(x, g->h, p, whole);
    }
    if (n > whole) {
        uint8_t last[16] = { 0 };
        memcpy(last, p + whole, n - whole);
        scx_gcm_hash(g, x, last, 16);
    }
}

static void scx_gcm_init(ScxGcm* g, const uint8_t* key, size_t kn) {
    static const uint8_t zero[16] = { 0 };
    uint8_t h[16];
    memset(g, 0, sizeof *g);
    g->rounds = kn == 16 ? 10 : kn == 24 ? 12 : 14;
#ifdef SCX_NI
    g->ni = scx_cpu();
    if (g->ni) scx_ni_expand(key, (int)(kn / 4), g->rounds, g->rk);
#endif
    if (!g->ni) aes_nohw_set_encrypt_key(key, (unsigned)(kn * 8), &g->soft);
    scx_gcm_ctr(g, zero, h, 1, zero);
    uint64_t hw[2] = { salivo_boring_load_u64_be(h), salivo_boring_load_u64_be(h + 8) };
    gcm_init_nohw(g->h, hw);
#ifdef SCX_NI
    if (g->ni) scx_ni_powers(g);
#endif
    scx_wipe(h, sizeof h);
    scx_wipe(hw, sizeof hw);
}

/* XORs n bytes with the key stream that starts at counter 2 */
static void scx_gcm_crypt(const ScxGcm* g, const uint8_t* nonce, const uint8_t* in, uint8_t* out, size_t n) {
    uint8_t iv[16];
    memcpy(iv, nonce, 12);
    uint32_t ctr = 2;
    salivo_boring_store_u32_be(iv + 12, ctr);
    size_t blocks = n / 16;
    if (blocks > 0) scx_gcm_ctr(g, in, out, blocks, iv);
    size_t done = blocks * 16;
    if (n > done) {
        uint8_t last[16] = { 0 };
        memcpy(last, in + done, n - done);
        salivo_boring_store_u32_be(iv + 12, ctr + (uint32_t)blocks);
        scx_gcm_ctr(g, last, last, 1, iv);
        memcpy(out + done, last, n - done);
        scx_wipe(last, sizeof last);
    }
}

static void scx_gcm_tag(const ScxGcm* g, const uint8_t* nonce, const uint8_t* ad, size_t an, const uint8_t* ct, size_t n, uint8_t tag[16]) {
    uint8_t x[16] = { 0 }, len[16], iv[16];
    scx_gcm_hash(g, x, ad, an);
    scx_gcm_hash(g, x, ct, n);
    salivo_boring_store_u64_be(len, (uint64_t)an * 8);
    salivo_boring_store_u64_be(len + 8, (uint64_t)n * 8);
    scx_gcm_hash(g, x, len, 16);
    memcpy(iv, nonce, 12);
    salivo_boring_store_u32_be(iv + 12, 1);
    scx_gcm_ctr(g, x, tag, 1, iv);
}

/* ---- both ciphers behind one call ------------------------------------------------------------------------------------- */

/* alg 1 AES-GCM (key 16, 24 or 32 bytes), 2 ChaCha20-Poly1305 (key 32 bytes).
   args: key, its length, nonce (12 bytes), additional data, its length, input, its length, output (may be the input) */
static int scx_aead_bad(long long alg, const long long* a) {
    if (a[4] < 0 || a[6] < 0) return 1;
    if (alg == 1) return !(a[1] == 16 || a[1] == 24 || a[1] == 32) || a[6] > 68719476704ll || a[4] > 0x1fffffffffffffffll;
    return alg != 2 || a[1] != 32 || a[6] > 0xffffffffll - 16 || a[4] > 0xffffffffll;
}

/* Writes the encrypted input and the 16-byte tag behind it: the output has room for the input and 16 bytes */
long long salivo_c_aead_seal(long long alg, long long args) {
    const long long* a = (const long long*)(uintptr_t)args;
    if (scx_aead_bad(alg, a)) return SCX_LEN;
    uint8_t* out = SCX_P(a[7]);
    size_t n = (size_t)a[6];
    if (alg == 2) {
        salivo_hacl_AEAD_Chacha20Poly1305_encrypt(out, out + n, SCX_P(a[5]), (uint32_t)n, SCX_P(a[3]), (uint32_t)a[4], SCX_P(a[0]), SCX_P(a[2]));
        return SCX_OK;
    }
    ScxGcm g;
    scx_gcm_init(&g, SCX_P(a[0]), (size_t)a[1]);
    scx_gcm_crypt(&g, SCX_P(a[2]), SCX_P(a[5]), out, n);
    scx_gcm_tag(&g, SCX_P(a[2]), SCX_P(a[3]), (size_t)a[4], out, n, out + n);
    scx_wipe(&g, sizeof g);
    return SCX_OK;
}

/* The input ends with the tag. Writes 16 bytes less than the input, or nothing when the tag is wrong (-1) */
long long salivo_c_aead_open(long long alg, long long args) {
    const long long* a = (const long long*)(uintptr_t)args;
    long long b[8];
    memcpy(b, a, sizeof b);
    b[6] = a[6] - 16;
    if (a[6] < 16) return SCX_BAD;
    if (scx_aead_bad(alg, b)) return SCX_LEN;
    uint8_t* in = SCX_P(a[5]);
    uint8_t* out = SCX_P(a[7]);
    size_t n = (size_t)b[6];
    if (alg == 2)
        return salivo_hacl_AEAD_Chacha20Poly1305_decrypt(out, in, (uint32_t)n, SCX_P(a[3]), (uint32_t)a[4], SCX_P(a[0]), SCX_P(a[2]), in + n) == 0 ? SCX_OK : SCX_BAD;
    ScxGcm g;
    uint8_t tag[16];
    scx_gcm_init(&g, SCX_P(a[0]), (size_t)a[1]);
    scx_gcm_tag(&g, SCX_P(a[2]), SCX_P(a[3]), (size_t)a[4], in, n, tag);
    int ok = scx_equal(tag, in + n, 16);
    if (ok) scx_gcm_crypt(&g, SCX_P(a[2]), in, out, n);
    scx_wipe(&g, sizeof g);
    scx_wipe(tag, sizeof tag);
    return ok ? SCX_OK : SCX_BAD;
}

/* ---- X25519 (RFC 7748) and Ed25519 (RFC 8032) -------------------------------------------------------------------------- */

void salivo_c_x25519_public(long long secret, long long out) { salivo_hacl_Curve25519_51_secret_to_public(SCX_P(out), SCX_P(secret)); }
/* -1 when the result is all zeros (the other side sent a point of small order) */
long long salivo_c_x25519(long long secret, long long peer, long long out) {
    return salivo_hacl_Curve25519_51_ecdh(SCX_P(out), SCX_P(secret), SCX_P(peer)) ? SCX_OK : SCX_BAD;
}
void salivo_c_ed25519_public(long long secret, long long out) { salivo_hacl_Ed25519_secret_to_public(SCX_P(out), SCX_P(secret)); }
long long salivo_c_ed25519_sign(long long secret, long long p, long long n, long long sig) {
    if (n < 0 || n > 0xffffffffll - 64) return SCX_LEN;
    salivo_hacl_Ed25519_sign(SCX_P(sig), SCX_P(secret), (uint32_t)n, SCX_P(p));
    return SCX_OK;
}
long long salivo_c_ed25519_verify(long long pub, long long p, long long n, long long sig) {
    if (n < 0 || n > 0xffffffffll - 64) return SCX_LEN;
    return salivo_hacl_Ed25519_verify(SCX_P(pub), (uint32_t)n, SCX_P(p), SCX_P(sig)) ? SCX_OK : SCX_BAD;
}

/* ---- ECDSA and ECDH on P-256 (FIPS 186-5, SP 800-56A): public keys are x and y, 64 bytes; signatures r and s, 64 bytes --- */

long long salivo_c_p256_public(long long secret, long long out) { return salivo_hacl_P256_dh_initiator(SCX_P(out), SCX_P(secret)) ? SCX_OK : SCX_BAD; }
long long salivo_c_p256_check(long long pub) { return salivo_hacl_P256_validate_public_key(SCX_P(pub)) ? SCX_OK : SCX_BAD; }
/* A point of 33 (compressed) or 65 bytes as x and y; also checks that it is on the curve */
long long salivo_c_p256_point(long long p, long long n, long long out) {
    int ok = 0;
    if (n == 33) ok = salivo_hacl_P256_compressed_to_raw(SCX_P(p), SCX_P(out));
    else if (n == 65) ok = salivo_hacl_P256_uncompressed_to_raw(SCX_P(p), SCX_P(out)) && salivo_hacl_P256_validate_public_key(SCX_P(out));
    return ok ? SCX_OK : SCX_BAD;
}
long long salivo_c_p256_dh(long long secret, long long peer, long long out) {
    uint8_t xy[64];
    int ok = salivo_hacl_P256_dh_responder(xy, SCX_P(peer), SCX_P(secret));
    if (ok) memcpy(SCX_P(out), xy, 32);
    scx_wipe(xy, sizeof xy);
    return ok ? SCX_OK : SCX_BAD;
}

/* Signs a hash of 32, 48 or 64 bytes with the nonce of RFC 6979 (HMAC-DRBG with SHA-256, 384 or 512, as the length tells),
 * so a weak random source cannot give the key away */
long long salivo_c_p256_sign(long long secret, long long digest, long long dn, long long sig) {
    static const uint8_t order[32] = { 0xff, 0xff, 0xff, 0xff, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xbc, 0xe6, 0xfa, 0xad, 0xa7, 0x17, 0x9e, 0x84, 0xf3, 0xb9, 0xca, 0xc2, 0xfc, 0x63, 0x25, 0x51 };
    if (dn != 32 && dn != 48 && dn != 64) return SCX_LEN;
    const int alg = dn == 32 ? 1 : dn == 48 ? 2 : 3;
    const size_t n = (size_t)dn;
    if (!salivo_hacl_P256_validate_private_key(SCX_P(secret))) return SCX_BAD;
    uint8_t k[64], v[64], t[64], msg[64 + 1 + 64];
    /* bits2octets: the first 32 bytes of the hash, less the order when they are not below it */
    uint8_t h[32];
    uint32_t borrow = 0;
    for (int i = 31; i >= 0; i--) {
        uint32_t d = (uint32_t)SCX_P(digest)[i] - order[i] - borrow;
        h[i] = (uint8_t)d;
        borrow = (d >> 8) & 1;
    }
    uint8_t keep = (uint8_t)(0 - borrow);
    for (int i = 0; i < 32; i++) h[i] = (uint8_t)((h[i] & ~keep) | (SCX_P(digest)[i] & keep));
    memset(v, 1, n);
    memset(k, 0, n);
    for (uint8_t step = 0; step < 2; step++) {
        memcpy(msg, v, n);
        msg[n] = step;
        memcpy(msg + n + 1, SCX_P(secret), 32);
        memcpy(msg + n + 33, h, 32);
        scx_hmac(alg, k, n, msg, n + 65, t);
        memcpy(k, t, n);
        scx_hmac(alg, k, n, v, n, t);
        memcpy(v, t, n);
    }
    int ok = 0;
    for (int tries = 0; tries < 64 && !ok; tries++) {
        scx_hmac(alg, k, n, v, n, t);
        memcpy(v, t, n);
        /* refuses a nonce outside 1 to order - 1, and r or s of 0 */
        ok = salivo_hacl_P256_ecdsa_sign_p256_without_hash(SCX_P(sig), (uint32_t)dn, SCX_P(digest), SCX_P(secret), v);
        if (!ok) {
            memcpy(msg, v, n);
            msg[n] = 0;
            scx_hmac(alg, k, n, msg, n + 1, t);
            memcpy(k, t, n);
            scx_hmac(alg, k, n, v, n, t);
            memcpy(v, t, n);
        }
    }
    scx_wipe(k, sizeof k);
    scx_wipe(v, sizeof v);
    scx_wipe(t, sizeof t);
    scx_wipe(msg, sizeof msg);
    return ok ? SCX_OK : SCX_BAD;
}

long long salivo_c_p256_verify(long long pub, long long digest, long long dn, long long sig) {
    if (dn < 32 || dn > 64) return SCX_LEN;
    return salivo_hacl_P256_ecdsa_verif_without_hash((uint32_t)dn, SCX_P(digest), SCX_P(pub), SCX_P(sig), SCX_P(sig) + 32) ? SCX_OK : SCX_BAD;
}
