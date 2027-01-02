/* SPDX-License-Identifier: FSL-1.1-ALv2 */
/* TLS on Windows: SChannel. TLS 1.2 everywhere, TLS 1.3 from Windows 11 and Server 2022 on (Windows 10 has a trial version of it
 * that Microsoft does not support, so it is not asked for there). Needs Windows 10 1809 or Server 2019: SCH_CREDENTIALS, the
 * only credentials with TLS 1.3, came with them.
 * SChannel's own check of certificates does not know the lists of tlsTrustFile and cannot say what is wrong, so it is turned off
 * (SCH_CRED_MANUAL_CRED_VALIDATION) and done here with the functions of crypt32, before a single byte of the program is sent.
 * Included by salivo_task_runtime.c after salivo_tls.inc. */
#ifndef SECURITY_WIN32
#define SECURITY_WIN32
#endif
#define SCHANNEL_USE_BLACKLISTS /* SCH_CREDENTIALS and TLS_PARAMETERS */
#include <subauth.h>
#include <security.h>
#include <schannel.h>
#include <wincrypt.h>
#include <ncrypt.h>
#include <bcrypt.h>
#include <sddl.h>
#include <wchar.h>
#ifndef CERT_CHAIN_DISABLE_AIA
#define CERT_CHAIN_DISABLE_AIA 0x00002000
#endif
#include <stddef.h>
/* named here too, and not only in the compiler's linker call: compilers up to 1.3.35 build this file and do not name them */
#pragma comment(lib, "secur32.lib")
#pragma comment(lib, "crypt32.lib")
#pragma comment(lib, "ncrypt.lib")

#ifndef SP_PROT_TLS1_3_SERVER
#define SP_PROT_TLS1_3_SERVER 0x00001000
#endif
#ifndef SP_PROT_TLS1_3_CLIENT
#define SP_PROT_TLS1_3_CLIENT 0x00002000
#endif
#define STLS_ISC_FLAGS (ISC_REQ_SEQUENCE_DETECT | ISC_REQ_REPLAY_DETECT | ISC_REQ_CONFIDENTIALITY | ISC_REQ_EXTENDED_ERROR | \
                        ISC_REQ_ALLOCATE_MEMORY | ISC_REQ_STREAM | ISC_REQ_MANUAL_CRED_VALIDATION)
#define STLS_ASC_FLAGS (ASC_REQ_SEQUENCE_DETECT | ASC_REQ_REPLAY_DETECT | ASC_REQ_CONFIDENTIALITY | ASC_REQ_EXTENDED_ERROR | \
                        ASC_REQ_ALLOCATE_MEMORY | ASC_REQ_STREAM)

typedef struct {
    HCERTSTORE trust; /* the certificates of tlsTrustFile, or the authorities of the clients */
    PCCERT_CONTEXT own;
    struct StlsScKey* key;
    CredHandle cred;
    int have_cred;
} StlsScConfig;

typedef struct { unsigned char* p; int n, cap; } StlsBytes;

typedef struct {
    CtxtHandle ctx;
    int have_ctx;
    int address;        /* the host is an address: it must not stand in the ClientHello */
    int over;           /* close_notify came */
    int supplied;       /* the server asked for a certificate and was told that there is none */
    int tls13;
    int no_alpn;        /* a server: the names of the client do not fit, so there is none */
    int finished, checked; /* the handshake, and after it the certificate of the server */
    int control;        /* a message of the protocol stands at the front of `in`, already decrypted */
    SecPkgContext_StreamSizes sizes;
    StlsBytes in, out;
    int plain_at, plain_n; /* decrypted bytes inside `in` that nobody has read yet */
    int next;              /* where the next record begins when those are read */
    wchar_t host[256];
} StlsSc;

static int stls_room(StlsBytes* b, int more) {
    if (b->cap - b->n >= more) return 1;
    int cap = b->cap ? b->cap : 4096;
    while (cap - b->n < more) {
        if (cap > (1 << 29)) return 0;
        cap *= 2;
    }
    unsigned char* p = (unsigned char*)realloc(b->p, (size_t)cap);
    if (!p) return 0;
    b->p = p;
    b->cap = cap;
    return 1;
}

static int stls_put(StlsBytes* b, const void* p, int n) {
    if (!stls_room(b, n)) return 0;
    memcpy(b->p + b->n, p, (size_t)n);
    b->n += n;
    return 1;
}

static void stls_cut(StlsBytes* b, int n) {
    memmove(b->p, b->p + n, (size_t)(b->n - n));
    b->n -= n;
}

static const char* stls_sc_reason(SECURITY_STATUS s, char* buf) {
    switch ((unsigned long)s) {
    case 0x80090326UL: return "the other side refused, or sent something that does not belong here (SEC_E_ILLEGAL_MESSAGE)";
    case 0x80090331UL: return "the two sides have no cipher or version in common (SEC_E_ALGORITHM_MISMATCH)";
    case 0x80090302UL: return "the two sides have no version in common (SEC_E_UNSUPPORTED_FUNCTION)";
    case 0x80090308UL: return "the answer is not TLS (SEC_E_INVALID_TOKEN)";
    case 0x8009030FUL: return "the data was changed on the way (SEC_E_MESSAGE_ALTERED)";
    case 0x80090330UL: return "a record cannot be decrypted (SEC_E_DECRYPT_FAILURE)";
    case 0x80090304UL: return "an internal error of Windows, or a refusal of the other side (SEC_E_INTERNAL_ERROR)";
    case 0x8009030DUL:
    case 0x8009030EUL: return "Windows cannot use the own certificate with its key (SEC_E_NO_CREDENTIALS)";
    case 0x80090327UL: return "the other side does not accept the certificate (SEC_E_CERT_UNKNOWN)";
    }
    snprintf(buf, 64, "SChannel error 0x%08lX", (unsigned long)s);
    return buf;
}

/* The build number of Windows. GetVersionEx tells programs without a manifest that they run on Windows 8 */
static unsigned long stls_windows_build(void) {
    typedef LONG(WINAPI * GetVersionFn)(OSVERSIONINFOW*);
    OSVERSIONINFOW v;
    memset(&v, 0, sizeof v);
    v.dwOSVersionInfoSize = sizeof v;
    HMODULE nt = GetModuleHandleW(L"ntdll.dll");
    GetVersionFn f = nt ? (GetVersionFn)(void*)GetProcAddress(nt, "RtlGetVersion") : 0;
    if (!f || f(&v) != 0) return 0;
    return v.dwMajorVersion >= 10 ? v.dwBuildNumber : 1;
}

static int stls_sys_cfg_new(StlsConfig* c) {
    c->native = calloc(1, sizeof(StlsScConfig));
    if (!c->native) { stls_say(c->text, "out of memory", 0, 0); return STLS_UNAVAILABLE; }
    if (stls_windows_build() < 17763) { stls_say(c->text, "TLS needs Windows 10 version 1809, Windows Server 2019 or a newer one", 0, 0); return STLS_UNAVAILABLE; }
    return 0;
}

static void stls_key_free(struct StlsScKey* k);

static void stls_sys_cfg_free(StlsConfig* c) {
    StlsScConfig* s = (StlsScConfig*)c->native;
    if (!s) return;
    if (s->have_cred) FreeCredentialsHandle(&s->cred);
    if (s->trust) CertCloseStore(s->trust, 0);
    if (s->own) CertFreeCertificateContext(s->own);
    stls_key_free(s->key);
    free(s);
}

static int stls_sys_trust(StlsConfig* c, const char* pem, int n) {
    StlsScConfig* s = (StlsScConfig*)c->native;
    static const char begin[] = "-----BEGIN CERTIFICATE-----", end[] = "-----END CERTIFICATE-----";
    HCERTSTORE store = CertOpenStore(CERT_STORE_PROV_MEMORY, 0, 0, CERT_STORE_CREATE_NEW_FLAG, 0);
    int count = 0, bad = store == 0;
    const char* at = pem;
    (void)n; /* a program's text ends with a 0 byte */
    while (!bad && (at = strstr(at, begin)) != 0) {
        const char* stop = strstr(at, end);
        bad = 1;
        if (!stop) break;
        stop += sizeof end - 1;
        DWORD len = 0;
        if (CryptStringToBinaryA(at, (DWORD)(stop - at), CRYPT_STRING_BASE64HEADER, 0, &len, 0, 0) && len > 0) {
            BYTE* der = (BYTE*)malloc(len);
            if (der && CryptStringToBinaryA(at, (DWORD)(stop - at), CRYPT_STRING_BASE64HEADER, der, &len, 0, 0) &&
                CertAddEncodedCertificateToStore(store, X509_ASN_ENCODING, der, len, CERT_STORE_ADD_USE_EXISTING, 0)) bad = 0;
            free(der);
        }
        count++;
        at = stop;
    }
    if (bad || count == 0) {
        stls_say(c->text, count ? "a trusted certificate cannot be read" : "no certificate in the list of trusted certificates", 0, 0);
        if (store) CertCloseStore(store, 0);
        return STLS_ARGUMENT;
    }
    if (s->trust) CertCloseStore(s->trust, 0);
    s->trust = store;
    return 0;
}

/* ---- the own certificate and its key ----
 * SChannel works in another process (lsass.exe) and opens the key by its name there; a key that lives only in this process is refused.
 * So the key gets a place in the key store of this user: under a random name, encrypted by Windows for this user, readable only by
 * this user and the system. It is deleted with the settings, and at the latest when the program ends.
 * A program that is killed cannot do that. So each key has a mutex of the same name, made before the key. Windows removes a mutex with
 * its last owner, however that one ends: a key of this computer without its mutex belongs to nobody any more, and the next program
 * with a certificate deletes it. Nothing else counts as proof: no answer, or another error than "no such mutex", leaves the key alone.
 * The name of the computer is part of the name, because the store can travel with the user (roaming profiles). */
#define STLS_KEY_PREFIX L"SalivoTls."

typedef struct StlsScKey {
    struct StlsScKey* next;
    NCRYPT_KEY_HANDLE key;
    HANDLE alive;     /* the mutex */
    wchar_t name[64];
} StlsScKey;

static SRWLOCK stls_key_lock = SRWLOCK_INIT;
static StlsScKey* stls_keys;   /* of this program */
static int stls_keys_ready;    /* the keys of killed programs were looked for */

static int stls_key_mutex_name(const wchar_t* key, wchar_t* out, int cap) { return swprintf(out, (size_t)cap, L"Global\\%ls", key) > 0; }

/* "SalivoTls.COMPUTER." */
static int stls_key_prefix(wchar_t* out, int cap) {
    wchar_t pc[MAX_COMPUTERNAME_LENGTH + 1];
    DWORD n = MAX_COMPUTERNAME_LENGTH + 1;
    return GetComputerNameW(pc, &n) && swprintf(out, (size_t)cap, L"%ls%ls.", STLS_KEY_PREFIX, pc) > 0;
}

/* Takes the key out of the store. NCryptDeleteKey also frees the handle when it works */
static void stls_key_remove(StlsScKey* k) {
    if (k->key && NCryptDeleteKey(k->key, NCRYPT_SILENT_FLAG) != 0) NCryptFreeObject(k->key);
    k->key = 0;
    if (k->alive) CloseHandle(k->alive); /* after the key: a key without a mutex is anybody's */
    k->alive = 0;
}

static void stls_key_free(StlsScKey* k) {
    if (!k) return;
    AcquireSRWLockExclusive(&stls_key_lock);
    for (StlsScKey** p = &stls_keys; *p; p = &(*p)->next) if (*p == k) { *p = k->next; break; }
    stls_key_remove(k);
    ReleaseSRWLockExclusive(&stls_key_lock);
    free(k);
}

/* At the end of the program. The blocks stay: settings may still point to them */
static void stls_keys_end(void) {
    AcquireSRWLockExclusive(&stls_key_lock);
    for (StlsScKey* k = stls_keys; k; k = k->next) stls_key_remove(k);
    ReleaseSRWLockExclusive(&stls_key_lock);
}

/* Ctrl+C and a closed window end a program without atexit */
static BOOL WINAPI stls_keys_console(DWORD what) {
    if (what == CTRL_C_EVENT || what == CTRL_BREAK_EVENT || what == CTRL_CLOSE_EVENT) stls_keys_end();
    return FALSE;
}

/* Deletes the keys that killed programs left behind */
static void stls_keys_sweep(NCRYPT_PROV_HANDLE store, const wchar_t* prefix) {
    size_t n = wcslen(prefix);
    wchar_t (*names)[64] = 0;
    int count = 0, cap = 0;
    NCryptKeyName* k = 0;
    void* at = 0;
    /* first all names, then the deleting: a list should not change while it is read */
    while (NCryptEnumKeys(store, 0, &k, &at, NCRYPT_SILENT_FLAG) == 0) {
        if (k->pszName && wcsncmp(k->pszName, prefix, n) == 0 && wcslen(k->pszName) == n + 32) {
            if (count == cap) {
                void* more = realloc(names, (size_t)(cap + 64) * sizeof *names);
                if (!more) { NCryptFreeBuffer(k); break; }
                names = (wchar_t(*)[64])more;
                cap += 64;
            }
            wcscpy(names[count++], k->pszName);
        }
        NCryptFreeBuffer(k);
    }
    if (at) NCryptFreeBuffer(at);
    for (int i = 0; i < count; i++) {
        wchar_t name[80];
        NCRYPT_KEY_HANDLE old = 0;
        if (!stls_key_mutex_name(names[i], name, 80)) continue;
        HANDLE m = OpenMutexW(SYNCHRONIZE, FALSE, name);
        if (m) { CloseHandle(m); continue; }
        if (GetLastError() != ERROR_FILE_NOT_FOUND) continue;
        if (NCryptOpenKey(store, &old, names[i], 0, NCRYPT_SILENT_FLAG) == 0 && NCryptDeleteKey(old, NCRYPT_SILENT_FLAG) != 0) NCryptFreeObject(old);
    }
    free(names);
}

/* Only this user and the system may open the key */
static SECURITY_STATUS stls_key_protect(NCRYPT_KEY_HANDLE key) {
    HANDLE token = 0;
    union { TOKEN_USER user; BYTE room[sizeof(TOKEN_USER) + SECURITY_MAX_SID_SIZE]; } u;
    DWORD n = 0;
    wchar_t* sid = 0;
    wchar_t text[300];
    PSECURITY_DESCRIPTOR sd = 0;
    SECURITY_STATUS r = NTE_FAIL;
    if (!OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, TRUE, &token) && !OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token)) return r;
    if (GetTokenInformation(token, TokenUser, &u, sizeof u, &n) && ConvertSidToStringSidW(u.user.User.Sid, &sid)) {
        if (swprintf(text, 300, L"D:P(A;;GA;;;%ls)(A;;GA;;;SY)", sid) > 0 && ConvertStringSecurityDescriptorToSecurityDescriptorW(text, SDDL_REVISION_1, &sd, 0)) {
            r = NCryptSetProperty(key, NCRYPT_SECURITY_DESCR_PROPERTY, (PBYTE)sd, GetSecurityDescriptorLength(sd), DACL_SECURITY_INFORMATION | NCRYPT_SILENT_FLAG);
            LocalFree(sd);
        }
        LocalFree(sid);
    }
    CloseHandle(token);
    return r;
}

static StlsScKey* stls_key_new(StlsConfig* c, unsigned char* pkcs8, int n) {
    NCRYPT_PROV_HANDLE store = 0;
    wchar_t prefix[40], mutex[80];
    unsigned char id[16];
    char code[40];
    const char* step = "its place cannot be made";
    SECURITY_STATUS r = NTE_FAIL;
    StlsScKey* k = (StlsScKey*)calloc(1, sizeof *k);
    if (!k) { stls_say(c->text, "out of memory", 0, 0); return 0; }
    AcquireSRWLockExclusive(&stls_key_lock);
    if (!stls_key_prefix(prefix, 40) || BCryptGenRandom(0, id, sizeof id, BCRYPT_USE_SYSTEM_PREFERRED_RNG) != 0 ||
        (r = NCryptOpenStorageProvider(&store, MS_KEY_STORAGE_PROVIDER, 0)) != 0) goto done;
    if (!stls_keys_ready) {
        stls_keys_sweep(store, prefix);
        atexit(stls_keys_end);
        SetConsoleCtrlHandler(stls_keys_console, TRUE);
        stls_keys_ready = 1;
    }
    wcscpy(k->name, prefix);
    for (int i = 0; i < 16; i++) swprintf(k->name + wcslen(prefix) + 2 * i, 3, L"%02x", id[i]);
    r = NTE_FAIL;
    if (!stls_key_mutex_name(k->name, mutex, 80) || !(k->alive = CreateMutexW(0, FALSE, mutex))) goto done;
    NCryptBuffer name = { (ULONG)((wcslen(k->name) + 1) * sizeof(wchar_t)), NCRYPTBUFFER_PKCS_KEY_NAME, k->name };
    NCryptBufferDesc more = { NCRYPTBUFFER_VERSION, 1, &name };
    step = "Windows does not take it, or it does not belong to the certificate";
    r = NCryptImportKey(store, 0, NCRYPT_PKCS8_PRIVATE_KEY_BLOB, &more, &k->key, pkcs8, (DWORD)n, NCRYPT_DO_NOT_FINALIZE_FLAG | NCRYPT_SILENT_FLAG);
    if (r) goto done;
    step = "it cannot be protected from other users";
    /* before the key is written to the disk */
    if ((r = stls_key_protect(k->key)) != 0) goto done;
    step = "it cannot be stored for this user";
    r = NCryptFinalizeKey(k->key, NCRYPT_SILENT_FLAG);
done:
    if (store) NCryptFreeObject(store);
    if (r == 0) { k->next = stls_keys; stls_keys = k; }
    else stls_key_remove(k);
    ReleaseSRWLockExclusive(&stls_key_lock);
    if (r == 0) return k;
    free(k);
    snprintf(code, sizeof code, " (0x%08lX)", (unsigned long)r);
    stls_say(c->text, "the private key cannot be used: ", step, code);
    return 0;
}

/* One value of DER: takes it from the front of in, when it has this tag */
typedef struct { const unsigned char* p; int n; } StlsDer;

static int stls_der(StlsDer* in, int tag, StlsDer* out) {
    if (in->n < 2 || in->p[0] != tag) return 0;
    int at = 2, n = in->p[1];
    if (n >= 0x80) {
        int k = n & 0x7f;
        if (k < 1 || k > 3 || in->n < 2 + k) return 0;
        for (n = 0; k > 0; k--) n = n << 8 | in->p[at++];
    }
    if (n > in->n - at) return 0;
    const unsigned char* p = in->p + at;
    in->n -= at + n;
    in->p = p + n;
    out->p = p; /* last: out may be in, for a value that goes on inside */
    out->n = n;
    return 1;
}

static int stls_der_is(StlsDer a, StlsDer b) { return a.n == b.n && memcmp(a.p, b.p, (size_t)a.n) == 0; }

/* Adds a value whose content is a, then b, then c (0 for none) */
static void stls_der_put(StlsBytes* out, int tag, const StlsDer* a, const StlsDer* b, const StlsDer* c) {
    int n = (a ? a->n : 0) + (b ? b->n : 0) + (c ? c->n : 0);
    unsigned char head[5] = { (unsigned char)tag };
    int h = 1;
    if (n < 0x80) head[h++] = (unsigned char)n;
    else {
        int k = n < 0x100 ? 1 : n < 0x10000 ? 2 : 3;
        head[h++] = (unsigned char)(0x80 | k);
        while (k-- > 0) head[h++] = (unsigned char)(n >> (8 * k));
    }
    stls_put(out, head, h);
    if (a) stls_put(out, a->p, a->n);
    if (b) stls_put(out, b->p, b->n);
    if (c) stls_put(out, c->p, c->n);
}

static const unsigned char stls_oid_rsa[] = { 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01 }, stls_oid_ec[] = { 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01 };

/* The key in the one form that Windows takes for every kind: PKCS #8, for a curve with the public point, which may be missing in the
 * file; the certificate has it. kind: 0 PKCS #8, 1 PKCS #1, 2 SEC 1. tmp is room for the parts; both buffers have room enough, so that no
 * copy of the key stays behind in a block that was too small. 0, or what is wrong */
static const char* stls_key_form(StlsDer der, int kind, PCCERT_CONTEXT cert, StlsBytes* tmp, StlsBytes* out) {
    static const char unreadable[] = "it cannot be read", foreign[] = "it does not belong to the certificate";
    static const unsigned char zero[] = { 2, 1, 0 }, one[] = { 2, 1, 1 }, none[] = { 5, 0 }, zeros[66];
    /* the attribute "for signatures", as Windows writes it for such keys itself. Without it a key on a curve is one for key exchange */
    static const unsigned char usage[] = { 0xa0, 0x0d, 0x30, 0x0b, 0x06, 0x03, 0x55, 0x1d, 0x0f, 0x31, 0x04, 0x03, 0x02, 0x00, 0x80 };
    const CERT_PUBLIC_KEY_INFO* pub = &cert->pCertInfo->SubjectPublicKeyInfo;
    StlsDer all, x, alg, oid = { stls_oid_rsa, sizeof stls_oid_rsa }, curve = { 0, 0 };
    const StlsDer rsa = { stls_oid_rsa, sizeof stls_oid_rsa }, ec = { stls_oid_ec, sizeof stls_oid_ec };
    const StlsDer v0 = { zero, 3 }, v1 = { one, 3 }, null = { none, 2 }, sign = { usage, sizeof usage };
    if (kind == 2) oid = ec;
    if (kind == 0) {
        if (!stls_der(&der, 0x30, &all) || !stls_der(&all, 2, &x) || !stls_der(&all, 0x30, &alg) || !stls_der(&alg, 6, &oid) || !stls_der(&all, 4, &der)) return unreadable;
        stls_der(&alg, 6, &curve);
    }
    const unsigned char* point = pub->PublicKey.pbData;
    const int points = (int)pub->PublicKey.cbData;
    StlsDer version, a, b, whole = der;
    if (!stls_der(&der, 0x30, &all) || !stls_der(&all, 2, &version)) return unreadable;
    if (stls_der_is(oid, rsa)) {
        StlsDer key = { point, points }, n, e;
        if (strcmp(pub->Algorithm.pszObjId, szOID_RSA_RSA) != 0) return foreign;
        if (!stls_der(&all, 2, &n) || !stls_der(&all, 2, &e)) return unreadable;
        if (!stls_der(&key, 0x30, &key) || !stls_der(&key, 2, &a) || !stls_der(&key, 2, &b) || !stls_der_is(a, n) || !stls_der_is(b, e)) return foreign;
        whole.n = (int)(der.p - whole.p); /* nothing that may stand behind it */
        stls_der_put(tmp, 6, &rsa, 0, 0);
        x.p = tmp->p; x.n = tmp->n;
        int from = tmp->n;
        stls_der_put(tmp, 0x30, &x, &null, 0);
        a.p = tmp->p + from; a.n = tmp->n - from;
        from = tmp->n;
        stls_der_put(tmp, 4, &whole, 0, 0);
        b.p = tmp->p + from; b.n = tmp->n - from;
        stls_der_put(out, 0x30, &v0, &a, &b);
        return 0;
    }
    if (!stls_der_is(oid, ec)) return "Windows takes only keys of the kinds RSA and EC (P-256, P-384, P-521) for TLS";
    StlsDer secret, t, own = { pub->Algorithm.Parameters.pbData, (int)pub->Algorithm.Parameters.cbData }, certcurve;
    if (!stls_der(&all, 4, &secret)) return unreadable;
    if (stls_der(&all, 0xa0, &t) && !stls_der(&t, 6, &t)) return "its curve is not one of P-256, P-384 and P-521";
    else if (curve.n == 0 && t.n > 0) curve = t;
    if (strcmp(pub->Algorithm.pszObjId, szOID_ECC_PUBLIC_KEY) != 0 || !stls_der(&own, 6, &certcurve)) return foreign;
    if (curve.n == 0) curve = certcurve;
    if (!stls_der_is(curve, certcurve)) return foreign;
    int size = (points - 1) / 2;
    if ((size != 32 && size != 48 && size != 66) || points != 2 * size + 1 || point[0] != 4) return "its curve is not one of P-256, P-384 and P-521";
    if (stls_der(&all, 0xa1, &t)) {
        StlsDer bits;
        if (!stls_der(&t, 3, &bits) || bits.n != points + 1 || bits.p[0] != 0) return unreadable;
        if (memcmp(bits.p + 1, point, (size_t)points) != 0) return foreign;
    }
    while (secret.n > size && secret.p[0] == 0) { secret.p++; secret.n--; }
    if (secret.n > size || secret.n == 0) return unreadable;
    /* the parts one behind the other in tmp, each made from those before */
    StlsDer part[5], fill = { zeros, size - secret.n }, lead = { zeros, 1 }, q = { point, points };
    int from = 0;
#define STLS_PART(i, tag, x, y, z) (from = tmp->n, stls_der_put(tmp, tag, x, y, z), part[i].p = tmp->p + from, part[i].n = tmp->n - from)
    STLS_PART(0, 4, &fill, &secret, 0);      /* the private number, with its full length */
    STLS_PART(1, 3, &lead, &q, 0);           /* the public point */
    STLS_PART(1, 0xa1, &part[1], 0, 0);
    STLS_PART(2, 0x30, &v1, &part[0], &part[1]);
    STLS_PART(2, 4, &part[2], 0, 0);
    STLS_PART(3, 6, &ec, 0, 0);
    STLS_PART(4, 6, &curve, 0, 0);
    STLS_PART(3, 0x30, &part[3], &part[4], 0);
    from = tmp->n;
    stls_put(tmp, part[2].p, part[2].n);
    stls_put(tmp, sign.p, sign.n);
    part[4].p = tmp->p + from;
    part[4].n = tmp->n - from;
#undef STLS_PART
    stls_der_put(out, 0x30, &v0, &part[3], &part[4]);
    return 0;
}

/* The next PEM block of this kind in *at as DER, 0 when there is none or it is damaged (*at is 0 when there is none). To free */
static BYTE* stls_pem(const char** at, const char* kind, DWORD* len) {
    char mark[64];
    snprintf(mark, sizeof mark, "-----BEGIN %s-----", kind);
    const char* from = strstr(*at, mark);
    *at = from;
    if (!from) return 0;
    snprintf(mark, sizeof mark, "-----END %s-----", kind);
    const char* stop = strstr(from, mark);
    *at = from + 1;
    if (!stop) return 0;
    stop += strlen(mark);
    *at = stop;
    if (!CryptStringToBinaryA(from, (DWORD)(stop - from), CRYPT_STRING_BASE64HEADER, 0, len, 0, 0) || *len == 0) return 0;
    BYTE* der = (BYTE*)malloc(*len);
    if (der && !CryptStringToBinaryA(from, (DWORD)(stop - from), CRYPT_STRING_BASE64HEADER, der, len, 0, 0)) { free(der); der = 0; }
    return der;
}

/* SChannel sends the certificates between the own one and the authority only when Windows has them in its store; those in the text are
 * not looked at. Without them most clients refuse the connection, so that is said here. 0: nothing is missing */
static int stls_sc_between(StlsConfig* c, PCCERT_CONTEXT cert) {
    if (CertCompareCertificateName(X509_ASN_ENCODING, &cert->pCertInfo->Issuer, &cert->pCertInfo->Subject)) return 0; /* an authority itself */
    HCERTSTORE store = CertOpenStore(CERT_STORE_PROV_SYSTEM_W, 0, 0, CERT_SYSTEM_STORE_CURRENT_USER | CERT_STORE_READONLY_FLAG | CERT_STORE_OPEN_EXISTING_FLAG, L"CA");
    PCCERT_CONTEXT found = store ? CertFindCertificateInStore(store, X509_ASN_ENCODING, 0, CERT_FIND_EXISTING, cert, 0) : 0;
    int missing = found == 0;
    if (found) CertFreeCertificateContext(found);
    if (store) CertCloseStore(store, 0);
    if (missing) {
        char name[160] = "";
        CertGetNameStringA(cert, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, 0, name, sizeof name);
        stls_say(c->text, "Windows sends a certificate between the own one and the authority only from its own store, and this one is not there: ", name,
                 ". Save it as a file and run: certutil -user -addstore CA FILE");
    }
    return missing;
}

static int stls_sys_identity(StlsConfig* c, const char* cert, int cn, const char* key, int kn) {
    static const char* const kinds[] = { "PRIVATE KEY", "RSA PRIVATE KEY", "EC PRIVATE KEY" };
    StlsScConfig* s = (StlsScConfig*)c->native;
    PCCERT_CONTEXT own = 0;
    const char* at = cert;
    const char* why = 0;
    int result = STLS_ARGUMENT, kind = 0;
    BYTE* der = 0;
    DWORD len = 0;
    StlsBytes tmp = { 0, 0, 0 }, pkcs8 = { 0, 0, 0 };
    (void)cn; (void)kn; /* both texts end with a 0 byte */
    for (;;) {
        PCCERT_CONTEXT x = 0;
        BYTE* d = stls_pem(&at, "CERTIFICATE", &len);
        if (!at) break;
        if (d) x = CertCreateCertificateContext(X509_ASN_ENCODING, d, len);
        free(d);
        if (!x) { stls_say(c->text, "the own certificate cannot be used: it cannot be read", 0, 0); goto done; }
        if (!own) { own = x; continue; }
        int missing = stls_sc_between(c, x);
        CertFreeCertificateContext(x);
        if (missing) { result = STLS_UNSUPPORTED; goto done; }
    }
    if (!own) { stls_say(c->text, "the own certificate cannot be used: there is none in the text", 0, 0); goto done; }
    for (; kind < 3; kind++) {
        at = key;
        der = stls_pem(&at, kinds[kind], &len);
        if (at) break;
    }
    if (strstr(key, "ENCRYPTED")) why = " (a key with a password has to be converted first)";
    else if (!der) why = kind < 3 ? ": it is damaged" : ": there is none in the text";
    if (why) { stls_say(c->text, "the private key cannot be read", why, 0); goto done; }
    if (!stls_room(&tmp, 8 * (int)len + 4096) || !stls_room(&pkcs8, 2 * (int)len + 1024)) { stls_say(c->text, "out of memory", 0, 0); result = STLS_UNAVAILABLE; goto done; }
    why = stls_key_form((StlsDer){ der, (int)len }, kind, own, &tmp, &pkcs8);
    if (why) { stls_say(c->text, "the private key cannot be used: ", why, 0); goto done; }
    StlsScKey* k = stls_key_new(c, pkcs8.p, pkcs8.n);
    if (!k) goto done;
    CRYPT_KEY_PROV_INFO where;
    memset(&where, 0, sizeof where);
    where.pwszContainerName = k->name;
    where.pwszProvName = (wchar_t*)MS_KEY_STORAGE_PROVIDER;
    where.dwFlags = NCRYPT_SILENT_FLAG;
    if (!CertSetCertificateContextProperty(own, CERT_KEY_PROV_INFO_PROP_ID, 0, &where)) {
        stls_key_free(k);
        stls_say(c->text, "the own certificate cannot be used: Windows does not connect it with its key", 0, 0);
        goto done;
    }
    /* settings take a certificate once; a second one replaces it */
    if (s->own) CertFreeCertificateContext(s->own);
    stls_key_free(s->key);
    s->own = own;
    s->key = k;
    own = 0;
    result = 0;
done:
    if (own) CertFreeCertificateContext(own);
    if (der) { SecureZeroMemory(der, len); free(der); }
    if (tmp.p) { SecureZeroMemory(tmp.p, (size_t)tmp.cap); free(tmp.p); }
    if (pkcs8.p) { SecureZeroMemory(pkcs8.p, (size_t)pkcs8.cap); free(pkcs8.p); }
    return result;
}

static int stls_sys_cfg_ready(StlsConfig* c) {
    StlsScConfig* s = (StlsScConfig*)c->native;
    int has13 = stls_windows_build() >= 20348;
    if (c->min_version == 13 && !has13) {
        stls_say(c->text, "this version of Windows has no TLS 1.3: it came with Windows 11 and Windows Server 2022", 0, 0);
        return STLS_UNSUPPORTED;
    }
    DWORD on = 0;
    if (c->min_version <= 12) on |= c->server ? SP_PROT_TLS1_2_SERVER : SP_PROT_TLS1_2_CLIENT;
    if (has13) on |= c->server ? SP_PROT_TLS1_3_SERVER : SP_PROT_TLS1_3_CLIENT;
    TLS_PARAMETERS tls;
    memset(&tls, 0, sizeof tls);
    tls.grbitDisabledProtocols = ~on;
    SCH_CREDENTIALS cred;
    memset(&cred, 0, sizeof cred);
    cred.dwVersion = SCH_CREDENTIALS_VERSION;
    cred.dwFlags = SCH_USE_STRONG_CRYPTO;
    if (c->server) cred.dwFlags |= SCH_CRED_NO_SYSTEM_MAPPER;
    else cred.dwFlags |= SCH_CRED_MANUAL_CRED_VALIDATION | SCH_CRED_NO_DEFAULT_CREDS;
    /* a client has to show its certificate each time */
    if (c->require_client) cred.dwFlags |= SCH_CRED_DISABLE_RECONNECTS;
    if (s->own) { cred.cCreds = 1; cred.paCred = &s->own; }
    cred.cTlsParameters = 1;
    cred.pTlsParameters = &tls;
    TimeStamp expiry;
    SECURITY_STATUS r = AcquireCredentialsHandleW(0, (wchar_t*)UNISP_NAME_W, c->server ? SECPKG_CRED_INBOUND : SECPKG_CRED_OUTBOUND, 0, &cred, 0, 0, &s->cred, &expiry);
    if (r != SEC_E_OK) {
        char b[64];
        stls_say(c->text, "SChannel cannot be started: ", stls_sc_reason(r, b), 0);
        return STLS_UNAVAILABLE;
    }
    s->have_cred = 1;
    return 0;
}

static int stls_sys_eng_new(StlsEngine* e) {
    StlsSc* s = (StlsSc*)calloc(1, sizeof *s);
    if (!s) { stls_say(e->text, "out of memory", 0, 0); return STLS_UNAVAILABLE; }
    e->native = s;
    if (!MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, e->host, -1, s->host, 256)) {
        stls_say(e->text, "the name of the host is not valid", 0, 0);
        return STLS_ARGUMENT;
    }
    unsigned char a[16];
    s->address = inet_pton(AF_INET, e->host, a) == 1 || inet_pton(AF_INET6, e->host, a) == 1;
    return 0;
}

static void stls_sys_eng_free(StlsEngine* e) {
    StlsSc* s = (StlsSc*)e->native;
    if (!s) return;
    if (s->have_ctx) DeleteSecurityContext(&s->ctx);
    if (s->in.p) SecureZeroMemory(s->in.p, (size_t)s->in.cap); /* records are decrypted in place */
    free(s->in.p);
    free(s->out.p);
    free(s);
    e->native = 0;
}

/* ---- the check of the certificate ---- */

/* 1 when the certificate names the address, 0 when it does not, -1 when host is not an address. A certificate without a SAN is
 * for nobody: Windows would take the name of the subject then, the other systems do not */
static int stls_sc_address(PCCERT_CONTEXT cert, const char* host) {
    unsigned char want[16];
    int n = inet_pton(AF_INET, host, want) == 1 ? 4 : inet_pton(AF_INET6, host, want) == 1 ? 16 : 0;
    PCERT_EXTENSION x = CertFindExtension(szOID_SUBJECT_ALT_NAME2, cert->pCertInfo->cExtension, cert->pCertInfo->rgExtension);
    if (!n) return x ? -1 : 0;
    CERT_ALT_NAME_INFO* names = 0;
    DWORD size = 0;
    int found = 0;
    if (x && CryptDecodeObjectEx(X509_ASN_ENCODING, X509_ALTERNATE_NAME, x->Value.pbData, x->Value.cbData, CRYPT_DECODE_ALLOC_FLAG, 0, &names, &size)) {
        for (DWORD i = 0; i < names->cAltEntry; i++) {
            CERT_ALT_NAME_ENTRY* a = &names->rgAltEntry[i];
            if (a->dwAltNameChoice == CERT_ALT_NAME_IP_ADDRESS && (int)a->IPAddress.cbData == n && memcmp(a->IPAddress.pbData, want, (size_t)n) == 0) found = 1;
        }
        LocalFree(names);
    }
    return found;
}

/* One check. It has a thread of its own, because Windows may load a root certificate from the network for it, which takes as long as it
 * takes. Who comes last, that thread or the one that waits, frees this */
typedef struct {
    volatile LONG refs;
    int client; /* the certificate is of a client */
    PCCERT_CONTEXT cert;
    HCERTSTORE trust; /* the certificates of tlsTrustFile, or 0: those of the system */
    char host[256];
    wchar_t name[256];
    int result;
    const char* why;
} StlsScCheck;

static void stls_sc_check_free(StlsScCheck* k) {
    if (InterlockedDecrement(&k->refs) != 0) return;
    if (k->cert) CertFreeCertificateContext(k->cert);
    if (k->trust) CertCloseStore(k->trust, 0);
    free(k);
}

static DWORD WINAPI stls_sc_check_main(void* p) {
    StlsScCheck* k = (StlsScCheck*)p;
    PCCERT_CONTEXT cert = k->cert;
    PCCERT_CHAIN_CONTEXT chain = 0;
    HCERTCHAINENGINE engine = 0;
    int result = STLS_UNTRUSTED;
    const char* why = "it cannot be checked";
    int ok = 1;
    if (k->trust) {
        CERT_CHAIN_ENGINE_CONFIG ec;
        memset(&ec, 0, sizeof ec);
        ec.cbSize = (DWORD)offsetof(CERT_CHAIN_ENGINE_CONFIG, dwExclusiveFlags); /* the form of Windows 7: no flags are needed */
        ec.hExclusiveRoot = k->trust;
        ok = CertCreateCertificateChainEngine(&ec, &engine) != 0;
    }
    CERT_CHAIN_PARA para;
    memset(&para, 0, sizeof para);
    para.cbSize = sizeof para;
    LPSTR usage[1] = { (LPSTR)(k->client ? szOID_PKIX_KP_CLIENT_AUTH : szOID_PKIX_KP_SERVER_AUTH) };
    para.RequestedUsage.dwType = USAGE_MATCH_TYPE_AND;
    para.RequestedUsage.Usage.cUsageIdentifier = 1;
    para.RequestedUsage.Usage.rgpszUsageIdentifier = usage;
    /* A certificate that the server left out is not loaded from the address that stands in the other one: the address is the server's
     * choice, nobody has checked it yet, and the other systems do not do it either. Root certificates are another matter: Windows
     * keeps only some of them and gets the others from Microsoft when they are needed first. That stays on */
    DWORD flags = CERT_CHAIN_DISABLE_AIA | (k->trust ? CERT_CHAIN_DISABLE_AUTH_ROOT_AUTO_UPDATE : 0);
    if (ok && CertGetCertificateChain(engine, cert, 0, cert->hCertStore, &para, flags, 0, &chain)) {
        int address = k->client ? 1 : stls_sc_address(cert, k->host);
        SSL_EXTRA_CERT_CHAIN_POLICY_PARA ssl;
        memset(&ssl, 0, sizeof ssl);
        ssl.cbSize = sizeof ssl;
        ssl.dwAuthType = k->client ? AUTHTYPE_CLIENT : AUTHTYPE_SERVER;
        ssl.pwszServerName = k->client ? 0 : k->name;
        if (address >= 0) ssl.fdwChecks = 0x00001000; /* SECURITY_FLAG_IGNORE_CERT_CN_INVALID: checked above */
        CERT_CHAIN_POLICY_PARA policy;
        memset(&policy, 0, sizeof policy);
        policy.cbSize = sizeof policy;
        policy.pvExtraPolicyPara = &ssl;
        CERT_CHAIN_POLICY_STATUS status;
        memset(&status, 0, sizeof status);
        status.cbSize = sizeof status;
        if (CertVerifyCertificateChainPolicy(CERT_CHAIN_POLICY_SSL, chain, &policy, &status)) {
            DWORD trust = chain->TrustStatus.dwErrorStatus;
            if (status.dwError == 0 && trust == 0) {
                result = address == 0 ? STLS_HOSTNAME : 0;
                why = "it is for other hosts";
            } else if ((trust & ~(DWORD)CERT_TRUST_IS_NOT_TIME_VALID) != 0) {
                /* more than the dates is wrong: that is the stronger reason */
                why = trust & (CERT_TRUST_IS_UNTRUSTED_ROOT | CERT_TRUST_IS_PARTIAL_CHAIN) ? "it does not lead to an authority that is trusted" :
                      trust & CERT_TRUST_IS_REVOKED ? "it was revoked" :
                      trust & CERT_TRUST_IS_NOT_SIGNATURE_VALID ? "its signature is wrong" :
                      trust & CERT_TRUST_IS_NOT_VALID_FOR_USAGE ? (k->client ? "it is not meant for a client" : "it is not meant for a server") : "its chain is not valid";
            } else if (trust & CERT_TRUST_IS_NOT_TIME_VALID) {
                result = STLS_EXPIRED;
                why = "it has expired or is not valid yet";
            } else if (status.dwError == (DWORD)CERT_E_CN_NO_MATCH) {
                result = STLS_HOSTNAME;
                why = "it is for other hosts";
            } else {
                why = "Windows does not accept it";
            }
        }
    }
    if (chain) CertFreeCertificateChain(chain);
    if (engine) CertFreeCertificateChainEngine(engine);
    k->result = result;
    k->why = why;
    stls_sc_check_free(k);
    return 0;
}

static int stls_sys_check(StlsEngine* e, long long ms) {
    StlsSc* s = (StlsSc*)e->native;
    StlsScConfig* cfg = (StlsScConfig*)e->cfg->native;
    int result = STLS_UNTRUSTED;
    const char* why = "it cannot be checked";
    StlsScCheck* k = (StlsScCheck*)calloc(1, sizeof *k);
    if (!k) { stls_say(e->text, "out of memory", 0, 0); s->out.n = 0; return STLS_UNAVAILABLE; }
    k->refs = 2;
    k->client = e->cfg->server;
    memcpy(k->host, e->host, sizeof k->host);
    memcpy(k->name, s->host, sizeof k->name);
    if (e->cfg->own_trust) k->trust = CertDuplicateStore(cfg->trust);
    HANDLE thread = 0;
    if (QueryContextAttributesW(&s->ctx, SECPKG_ATTR_REMOTE_CERT_CONTEXT, &k->cert) != SEC_E_OK || !k->cert) why = k->client ? "it sent none" : "the server sent none";
    else thread = CreateThread(0, 0, stls_sc_check_main, k, 0, 0);
    if (!thread) {
        k->refs = 1;
    } else {
        DWORD wait = WaitForSingleObject(thread, ms <= 0 ? INFINITE : ms > 0x7ffffffe ? 0x7ffffffe : (DWORD)ms);
        CloseHandle(thread);
        if (wait == WAIT_OBJECT_0) { result = k->result; why = k->why; }
        else { result = STLS_LATE; why = "Windows did not finish the check in time"; }
    }
    stls_sc_check_free(k);
    if (result) {
        char who[300];
        s->out.n = 0;
        snprintf(who, sizeof who, "the certificate of %s: ", e->cfg->server ? "the client" : e->host);
        stls_say(e->text, who, why, 0);
    } else s->checked = 1;
    return result;
}

/* ---- the handshake ---- */

/* One call of InitializeSecurityContext, or for a server AcceptSecurityContext, with the n bytes at p (0: the first call, or to end the connection). What it has for the
 * network is added to out; *used gets the number of bytes it took */
static SECURITY_STATUS stls_sc_step(StlsEngine* e, unsigned char* p, int n, int* used) {
    StlsSc* s = (StlsSc*)e->native;
    StlsScConfig* cfg = (StlsScConfig*)e->cfg->native;
    SecBuffer ib[3], ob[3];
    SecBufferDesc id = { SECBUFFER_VERSION, 2, ib }, od = { SECBUFFER_VERSION, 3, ob };
    unsigned char alpn[300];
    memset(ib, 0, sizeof ib);
    memset(ob, 0, sizeof ob);
    SecBufferDesc* input = 0;
    if (n > 0) {
        ib[0].BufferType = SECBUFFER_TOKEN;
        ib[0].pvBuffer = p;
        ib[0].cbBuffer = (unsigned long)n;
        ib[1].BufferType = SECBUFFER_EMPTY;
        input = &id;
    }
    if (!s->have_ctx && e->alpn_len && !s->no_alpn) {
        /* SEC_APPLICATION_PROTOCOLS: the size of what follows, the extension, the size of the list, the list. For a client it is all that
         * the first call gets, for a server it stands behind the first message */
        unsigned lists = 4 + 2 + (unsigned)e->alpn_len, ext = (unsigned)SecApplicationProtocolNegotiationExt_ALPN;
        unsigned short size = (unsigned short)e->alpn_len;
        int i = n > 0 ? 2 : 0;
        memcpy(alpn, &lists, 4);
        memcpy(alpn + 4, &ext, 4);
        memcpy(alpn + 8, &size, 2);
        memcpy(alpn + 10, e->alpn, (size_t)e->alpn_len);
        ib[i].BufferType = SECBUFFER_APPLICATION_PROTOCOLS;
        ib[i].pvBuffer = alpn;
        ib[i].cbBuffer = 10 + (unsigned long)e->alpn_len;
        id.cBuffers = (unsigned long)i + 1;
        input = &id;
    }
    ob[0].BufferType = SECBUFFER_TOKEN;
    ob[1].BufferType = SECBUFFER_ALERT;
    ob[2].BufferType = SECBUFFER_EMPTY;
    DWORD got = 0;
    TimeStamp expiry;
    SECURITY_STATUS r;
    if (e->cfg->server)
        r = AcceptSecurityContext(&cfg->cred, s->have_ctx ? &s->ctx : 0, input, STLS_ASC_FLAGS | (e->cfg->require_client ? ASC_REQ_MUTUAL_AUTH : 0), 0,
                                  &s->ctx, &od, &got, &expiry);
    else
        r = InitializeSecurityContextW(&cfg->cred, s->have_ctx ? &s->ctx : 0, s->address ? 0 : s->host,
                                       STLS_ISC_FLAGS | (s->supplied ? ISC_REQ_USE_SUPPLIED_CREDS : 0), 0, 0, input, 0, &s->ctx, &od, &got, &expiry);
    if (r == SEC_E_OK || r == SEC_I_CONTINUE_NEEDED) s->have_ctx = 1;
    for (int i = 0; i < 2; i++) {
        if (!ob[i].pvBuffer) continue;
        if (r != SEC_E_INCOMPLETE_MESSAGE && ob[i].cbBuffer && !stls_put(&s->out, ob[i].pvBuffer, (int)ob[i].cbBuffer)) r = SEC_E_INSUFFICIENT_MEMORY;
        FreeContextBuffer(ob[i].pvBuffer);
    }
    *used = n;
    /* with bytes left over, the second input buffer says how many at the end were not touched */
    if (n > 0 && ib[1].BufferType == SECBUFFER_EXTRA && ib[1].cbBuffer > 0 && ib[1].cbBuffer <= (unsigned long)n) *used = n - (int)ib[1].cbBuffer;
    return r;
}

static int stls_sys_handshake(StlsEngine* e) {
    StlsSc* s = (StlsSc*)e->native;
    /* a server looks at a certificate only when it asked for one */
    const int check = e->cfg->server ? e->cfg->require_client : !e->cfg->skip_verify;
    if (s->finished) return s->checked || !check ? 0 : STLS_CHECK;
    for (;;) {
        int used = 0;
        if ((s->have_ctx || e->cfg->server) && s->in.n == 0) return STLS_WANT;
        if (e->cfg->server && !s->have_ctx && (s->in.p[0] != 22 || (s->in.n > 1 && s->in.p[1] != 3) || (s->in.n > 4 && (s->in.p[3] << 8 | s->in.p[4]) > 16384))) {
            /* not the first record of a client. SChannel could take two letters of a text for a length and wait for the rest */
            stls_say(e->text, "the TLS handshake failed: the client does not speak TLS", 0, 0);
            return STLS_HANDSHAKE;
        }
        SECURITY_STATUS r = stls_sc_step(e, s->in.p, s->in.n, &used);
        if (r == SEC_E_INCOMPLETE_MESSAGE) return STLS_WANT;
        if ((unsigned long)r == 0x80090367UL && e->cfg->server && !s->have_ctx && !s->no_alpn) {
            /* SEC_E_APPLICATION_PROTOCOL_MISMATCH: once more without names, and the connection has no protocol, as on Linux. Nothing was sent */
            s->no_alpn = 1;
            s->out.n = 0;
            continue;
        }
        if (r == SEC_I_INCOMPLETE_CREDENTIALS && !s->supplied) {
            /* the server asks for a certificate. Once more with the same bytes: there is none, and the server decides */
            s->supplied = 1;
            continue;
        }
        if (r == SEC_I_CONTINUE_NEEDED || r == SEC_E_OK) {
            stls_cut(&s->in, used);
            if (r == SEC_I_CONTINUE_NEEDED) continue;
            SecPkgContext_ConnectionInfo info;
            memset(&info, 0, sizeof info);
            if (QueryContextAttributesW(&s->ctx, SECPKG_ATTR_STREAM_SIZES, &s->sizes) != SEC_E_OK) {
                stls_say(e->text, "the TLS handshake failed: no sizes of the records", 0, 0);
                return STLS_HANDSHAKE;
            }
            QueryContextAttributesW(&s->ctx, SECPKG_ATTR_CONNECTION_INFO, &info);
            s->tls13 = (info.dwProtocol & (SP_PROT_TLS1_3_CLIENT | SP_PROT_TLS1_3_SERVER)) != 0;
            if (!s->tls13 && (e->cfg->min_version == 13 || !(info.dwProtocol & (SP_PROT_TLS1_2_CLIENT | SP_PROT_TLS1_2_SERVER)))) {
                s->out.n = 0;
                stls_say(e->text, "the TLS handshake failed: the two sides have no version in common", 0, 0);
                return STLS_HANDSHAKE;
            }
            s->finished = 1;
            return check ? STLS_CHECK : 0; /* the last message waits in `out` for the answer */
        }
        char b[64];
        stls_say(e->text, "the TLS handshake failed: ", stls_sc_reason(r, b), 0);
        return STLS_HANDSHAKE;
    }
}

static int stls_sys_feed(StlsEngine* e, const unsigned char* p, int n) {
    StlsSc* s = (StlsSc*)e->native;
    if (stls_put(&s->in, p, n)) return 0;
    stls_say(e->text, "out of memory", 0, 0);
    return STLS_PROTOCOL;
}

static int stls_sys_pending(StlsEngine* e) { return ((StlsSc*)e->native)->out.n; }

static int stls_sys_drain(StlsEngine* e, unsigned char* p, int cap) {
    StlsSc* s = (StlsSc*)e->native;
    int n = s->out.n < cap ? s->out.n : cap;
    memcpy(p, s->out.p, (size_t)n);
    stls_cut(&s->out, n);
    return n;
}

/* ---- data ---- */

static int stls_sc_bad(StlsEngine* e, SECURITY_STATUS r) {
    char b[64];
    stls_say(e->text, "the TLS connection failed: ", stls_sc_reason(r, b), 0);
    return STLS_PROTOCOL;
}

/* A message of the protocol itself stands at the front of `in` (SEC_I_RENEGOTIATE). In TLS 1.3 that is a session ticket or a change
 * of keys: InitializeSecurityContext takes it and may have an answer. (In TLS 1.2 the server wants a new handshake, in which it
 * could show another certificate: refused below, as OpenSSL is told to do on Linux) */
static int stls_sc_control(StlsEngine* e) {
    StlsSc* s = (StlsSc*)e->native;
    int used = 0;
    for (;;) {
        if (s->in.n == 0) return STLS_WANT;
        SECURITY_STATUS r = stls_sc_step(e, s->in.p, s->in.n, &used);
        if (r == SEC_E_INCOMPLETE_MESSAGE) return STLS_WANT;
        if (r != SEC_E_OK && r != SEC_I_CONTINUE_NEEDED) return stls_sc_bad(e, r);
        stls_cut(&s->in, used);
        if (r == SEC_E_OK) break;
    }
    s->control = 0;
    /* the record sizes can change with the keys */
    QueryContextAttributesW(&s->ctx, SECPKG_ATTR_STREAM_SIZES, &s->sizes);
    return 0;
}

static int stls_sys_read(StlsEngine* e, unsigned char* p, int cap) {
    StlsSc* s = (StlsSc*)e->native;
    for (;;) {
        if (s->plain_n > 0) {
            int n = s->plain_n < cap ? s->plain_n : cap;
            memcpy(p, s->in.p + s->plain_at, (size_t)n);
            s->plain_at += n;
            s->plain_n -= n;
            if (s->plain_n == 0) { stls_cut(&s->in, s->next); s->next = 0; }
            return n;
        }
        if (s->over) return STLS_CLOSED;
        if (s->control) {
            int k = stls_sc_control(e);
            if (k) return k;
        }
        if (s->in.n == 0) return STLS_WANT;
        SecBuffer b[4];
        SecBufferDesc d = { SECBUFFER_VERSION, 4, b };
        memset(b, 0, sizeof b);
        b[0].BufferType = SECBUFFER_DATA;
        b[0].pvBuffer = s->in.p;
        b[0].cbBuffer = (unsigned long)s->in.n;
        for (int i = 1; i < 4; i++) b[i].BufferType = SECBUFFER_EMPTY;
        int alert = s->in.p[0] == 21; /* the type of the record, which TLS 1.2 shows */
        SECURITY_STATUS r = DecryptMessage(&s->ctx, &d, 0, 0);
        if (r == SEC_E_INCOMPLETE_MESSAGE) return STLS_WANT;
        if (r != SEC_E_OK && r != SEC_I_RENEGOTIATE && r != SEC_I_CONTEXT_EXPIRED) return stls_sc_bad(e, r);
        int next = s->in.n;
        for (int i = 1; i < 4; i++) {
            if (b[i].BufferType == SECBUFFER_DATA && b[i].cbBuffer > 0) {
                s->plain_at = (int)((unsigned char*)b[i].pvBuffer - s->in.p);
                s->plain_n = (int)b[i].cbBuffer;
            }
            if (b[i].BufferType == SECBUFFER_EXTRA && b[i].cbBuffer > 0) next = s->in.n - (int)b[i].cbBuffer;
        }
        /* Wine answers the closing message with "no data" instead. An error message would have been an error */
        if (r == SEC_E_OK && alert && s->plain_n == 0) r = SEC_I_CONTEXT_EXPIRED;
        if (r == SEC_I_CONTEXT_EXPIRED) { s->over = 1; s->plain_n = 0; return STLS_CLOSED; }
        if (r == SEC_I_RENEGOTIATE) {
            /* what follows is the message, not encrypted any more; such a record has no data */
            s->plain_n = 0;
            stls_cut(&s->in, next);
            if (!s->tls13) {
                stls_say(e->text, "the other side wants to negotiate again (TLS 1.2), which is not supported", 0, 0);
                return STLS_PROTOCOL;
            }
            s->control = s->in.n > 0;
            continue;
        }
        s->next = next;
        if (s->plain_n == 0) { stls_cut(&s->in, next); s->next = 0; } /* an empty record */
    }
}

static int stls_sys_write(StlsEngine* e, const unsigned char* p, int n) {
    StlsSc* s = (StlsSc*)e->native;
    int max = (int)s->sizes.cbMaximumMessage, head = (int)s->sizes.cbHeader, tail = (int)s->sizes.cbTrailer;
    if (n > max) n = max;
    if (n == 0) return 0;
    if (!stls_room(&s->out, head + n + tail)) { stls_say(e->text, "out of memory", 0, 0); return STLS_PROTOCOL; }
    unsigned char* at = s->out.p + s->out.n;
    memcpy(at + head, p, (size_t)n);
    SecBuffer b[4];
    SecBufferDesc d = { SECBUFFER_VERSION, 4, b };
    memset(b, 0, sizeof b);
    b[0].BufferType = SECBUFFER_STREAM_HEADER;
    b[0].pvBuffer = at;
    b[0].cbBuffer = (unsigned long)head;
    b[1].BufferType = SECBUFFER_DATA;
    b[1].pvBuffer = at + head;
    b[1].cbBuffer = (unsigned long)n;
    b[2].BufferType = SECBUFFER_STREAM_TRAILER;
    b[2].pvBuffer = at + head + n;
    b[2].cbBuffer = (unsigned long)tail;
    b[3].BufferType = SECBUFFER_EMPTY;
    SECURITY_STATUS r = EncryptMessage(&s->ctx, 0, &d, 0);
    if (r != SEC_E_OK) return stls_sc_bad(e, r);
    s->out.n += (int)(b[0].cbBuffer + b[1].cbBuffer + b[2].cbBuffer);
    return n;
}

static int stls_sys_half(void) { return 1; }
static void stls_sys_close(StlsEngine* e) {
    StlsSc* s = (StlsSc*)e->native;
    DWORD what = SCHANNEL_SHUTDOWN;
    SecBuffer b = { sizeof what, SECBUFFER_TOKEN, &what };
    SecBufferDesc d = { SECBUFFER_VERSION, 1, &b };
    int used = 0;
    if (ApplyControlToken(&s->ctx, &d) == SEC_E_OK) stls_sc_step(e, 0, 0, &used);
}

static int stls_sys_info(StlsEngine* e, int what, unsigned char* out, int cap) {
    StlsSc* s = (StlsSc*)e->native;
    char text[260];
    text[0] = 0;
    if (what == 0) strcpy(text, s->tls13 ? "TLSv1.3" : "TLSv1.2");
    if (what == 1) {
        SecPkgContext_CipherInfo ci;
        memset(&ci, 0, sizeof ci);
        ci.dwVersion = SECPKGCONTEXT_CIPHERINFO_V1;
        if (QueryContextAttributesW(&s->ctx, SECPKG_ATTR_CIPHER_INFO, &ci) == SEC_E_OK)
            WideCharToMultiByte(CP_UTF8, 0, ci.szCipherSuite, -1, text, sizeof text, 0, 0);
    }
    if (what == 2) {
        SecPkgContext_ApplicationProtocol a;
        memset(&a, 0, sizeof a);
        if (QueryContextAttributesW(&s->ctx, SECPKG_ATTR_APPLICATION_PROTOCOL, &a) == SEC_E_OK &&
            a.ProtoNegoStatus == SecApplicationProtocolNegotiationStatus_Success && a.ProtocolIdSize < sizeof text) {
            memcpy(text, a.ProtocolId, a.ProtocolIdSize);
            text[a.ProtocolIdSize] = 0;
        }
    }
    if (what == 3) {
        PCCERT_CONTEXT cert = 0;
        int n = 0;
        if (QueryContextAttributesW(&s->ctx, SECPKG_ATTR_REMOTE_CERT_CONTEXT, &cert) == SEC_E_OK && cert) {
            n = (int)cert->cbCertEncoded;
            if (n <= cap) memcpy(out, cert->pbCertEncoded, (size_t)n);
            CertFreeCertificateContext(cert);
        }
        return n;
    }
    int n = (int)strlen(text);
    if (n <= cap) memcpy(out, text, (size_t)n);
    return n;
}
