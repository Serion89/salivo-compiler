#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <math.h>
#include <limits.h>

static uint64_t rng_state = 0x9E3779B97F4A7C15ULL;
static uint64_t next_u64(void) {
    uint64_t x = rng_state;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    rng_state = x;
    return x;
}

static void write_u64(FILE* f, uint64_t v) { fwrite(&v, 8, 1, f); }
static void write_i32(FILE* f, int32_t v) { fwrite(&v, 4, 1, f); }
static void write_str(FILE* f, const char* s, size_t n) {
    write_i32(f, (int32_t)n);
    if (n) fwrite(s, 1, n, f);
}

static double pick_double(uint64_t r) {
    switch (r & 15) {
        case 0: return 0.0;
        case 1: return -0.0;
        case 2: return INFINITY;
        case 3: return -INFINITY;
        case 4: { uint64_t q = 0x7ff8000000000000ULL; double d; memcpy(&d, &q, 8); return d; }
        case 5: { uint64_t s = (r & 16) ? (1ULL << 63) : 0; uint64_t q = s | (next_u64() & 0x000fffffffffffffULL); double d; memcpy(&d, &q, 8); return d; } // subnormal
        case 6: return 9.999;
        case 7: return 9.999e-5;
        case 8: return 0.5;
        case 9: return 1.25;
        case 10: return 2.5;
        case 11: return 123456789.987654321;
        case 12: return 1e-4;
        case 13: return 1e-5;
        case 14: return 1e6;
        default: {
            int exp = 1013 + (int)((r >> 8) & 31);
            uint64_t q = ((r & 16) ? (1ULL << 63) : 0) | ((uint64_t)exp << 52) | (next_u64() & 0x000fffffffffffffULL);
            double d; memcpy(&d, &q, 8); return d;
        }
    }
}

static void emit_case(FILE* f, int cap, const char* fmt, uint64_t s0, int is_str, const char* str_arg, int ret, const char* out) {
    write_i32(f, cap);
    write_str(f, fmt, strlen(fmt));
    write_i32(f, is_str);
    if (is_str) {
        write_str(f, str_arg ? str_arg : "", str_arg ? strlen(str_arg) : 0);
        write_i32(f, str_arg ? 1 : 0);
    } else {
        write_u64(f, s0);
    }
    write_i32(f, ret);
    size_t out_n = (cap > 0 && out) ? strlen(out) : 0;
    write_str(f, out ? out : "", out_n);
}

int main(int argc, char** argv) {
    if (argc < 2) { fprintf(stderr, "usage: gen <out.bin> [count]\n"); return 1; }
    int N = (argc >= 3) ? atoi(argv[2]) : 100000;
    FILE* f = fopen(argv[1], "wb");
    if (!f) { perror("fopen"); return 1; }

    write_i32(f, N);
    char buf[512];
    char fmt[64];
    const char* flags_list[] = {"", "-", "+", " ", "#", "0", "-+", "+0", " 0", "#0", "-#", "+#"};
    const char* int_specs[] = {"d", "i", "u", "o", "x", "X", "ld", "lu", "lx", "lld", "llu", "llx", "hd", "hu", "hhd", "hhu", "zd", "zu"};
    const char* flt_specs[] = {"f", "F", "e", "E", "g", "G"};
    const char* sample_strs[] = {"", "a", "hello", "hello world 1234567890", "x\ty\nz", NULL};

    for (int i = 0; i < N; i++) {
        uint64_t r = next_u64();
        int cap = 128;
        if ((r & 31) == 0) cap = 0;
        else if ((r & 31) == 1) cap = 1;
        else if ((r & 31) == 2) cap = 5;
        else if ((r & 31) == 3) cap = 12;

        const char* fl = flags_list[(r >> 5) % (sizeof(flags_list)/sizeof(flags_list[0]))];
        int width = -1;
        if (((r >> 10) & 3) == 1) width = (int)((r >> 12) % 24);
        int prec = -1;
        if (((r >> 17) & 3) == 1) prec = (int)((r >> 19) % 16);

        char wp[32];
        wp[0] = 0;
        if (width >= 0 && prec >= 0) snprintf(wp, sizeof(wp), "%d.%d", width, prec);
        else if (width >= 0) snprintf(wp, sizeof(wp), "%d", width);
        else if (prec >= 0) snprintf(wp, sizeof(wp), ".%d", prec);

        int kind = (int)((r >> 24) % 10);
        memset(buf, 0x5A, sizeof(buf));
        if (kind < 4) {
            // integer
            const char* sp = int_specs[(r >> 28) % (sizeof(int_specs)/sizeof(int_specs[0]))];
            snprintf(fmt, sizeof(fmt), "[%%%s%s%s]", fl, wp, sp);
            uint64_t val = next_u64();
            if ((r & (1ULL << 40)) == 0) val = (uint64_t)(int64_t)((int32_t)val);
            if ((i & 63) == 0) val = 0;
            else if ((i & 63) == 1) val = (uint64_t)INT_MIN;
            else if ((i & 63) == 2) val = (uint64_t)INT_MAX;
            else if ((i & 63) == 3) val = (uint64_t)LLONG_MIN;
            else if ((i & 63) == 4) val = (uint64_t)LLONG_MAX;
            else if ((i & 63) == 5) val = ULLONG_MAX;
            int ret;
            if (strcmp(sp, "lld") == 0) ret = snprintf(cap ? buf : NULL, (size_t)cap, fmt, (long long)val);
            else if (strcmp(sp, "llu") == 0 || strcmp(sp, "llx") == 0) ret = snprintf(cap ? buf : NULL, (size_t)cap, fmt, (unsigned long long)val);
            else if (strcmp(sp, "ld") == 0) ret = snprintf(cap ? buf : NULL, (size_t)cap, fmt, (long)val);
            else if (strcmp(sp, "lu") == 0 || strcmp(sp, "lx") == 0) ret = snprintf(cap ? buf : NULL, (size_t)cap, fmt, (unsigned long)val);
            else if (strcmp(sp, "zd") == 0) ret = snprintf(cap ? buf : NULL, (size_t)cap, fmt, (ptrdiff_t)val);
            else if (strcmp(sp, "zu") == 0) ret = snprintf(cap ? buf : NULL, (size_t)cap, fmt, (size_t)val);
            else if (strcmp(sp, "hd") == 0) ret = snprintf(cap ? buf : NULL, (size_t)cap, fmt, (int)(short)val);
            else if (strcmp(sp, "hu") == 0) ret = snprintf(cap ? buf : NULL, (size_t)cap, fmt, (unsigned int)(unsigned short)val);
            else if (strcmp(sp, "hhd") == 0) ret = snprintf(cap ? buf : NULL, (size_t)cap, fmt, (int)(signed char)val);
            else if (strcmp(sp, "hhu") == 0) ret = snprintf(cap ? buf : NULL, (size_t)cap, fmt, (unsigned int)(unsigned char)val);
            else if (sp[0] == 'u' || sp[0] == 'o' || sp[0] == 'x' || sp[0] == 'X') ret = snprintf(cap ? buf : NULL, (size_t)cap, fmt, (unsigned int)val);
            else ret = snprintf(cap ? buf : NULL, (size_t)cap, fmt, (int)val);
            emit_case(f, cap, fmt, val, 0, NULL, ret, cap ? buf : "");
        } else if (kind < 8) {
            // float
            const char* sp = flt_specs[(r >> 28) % (sizeof(flt_specs)/sizeof(flt_specs[0]))];
            snprintf(fmt, sizeof(fmt), "<%%%s%s%s>", fl, wp, sp);
            double d = pick_double(next_u64());
            uint64_t bits; memcpy(&bits, &d, 8);
            // Skip negative/signaling NaN formatting quirks where libc prints "-nan(ind)" vs "nan"
            if (isnan(d)) {
                uint64_t q = 0x7ff8000000000000ULL;
                memcpy(&d, &q, 8);
                bits = q;
            }
#ifdef _WIN32
            // Windows UCRT bug: "%#.0f"/"%#.0E" inserts '.' inside "inf"/"nan" ("-.inf", "N.AN").
            if (!isfinite(d) && strchr(fl, '#') && prec == 0) {
                i--;
                continue;
            }
#endif
            int ret = snprintf(cap ? buf : NULL, (size_t)cap, fmt, d);
            // Normalize UCRT "-nan(ind)" / "nan(ind)" or glibc differences only if needed; check verbatim first
            emit_case(f, cap, fmt, bits, 0, NULL, ret, cap ? buf : "");
        } else if (kind == 8) {
            // string
            const char* sarg = sample_strs[(r >> 28) % 6];
            char wps[32];
            if (prec >= 0) snprintf(wps, sizeof(wps), "%s.%d", (width >= 0 ? "" : ""), prec);
            if (width >= 0 && prec >= 0) snprintf(fmt, sizeof(fmt), "|%%%s%d.%ds|", (strchr(fl, '-') ? "-" : ""), width, prec);
            else if (width >= 0) snprintf(fmt, sizeof(fmt), "|%%%s%ds|", (strchr(fl, '-') ? "-" : ""), width);
            else if (prec >= 0) snprintf(fmt, sizeof(fmt), "|%%%s.%ds|", (strchr(fl, '-') ? "-" : ""), prec);
            else snprintf(fmt, sizeof(fmt), "|%%s|");
            (void)wps;
#ifndef _WIN32
            // glibc prints "" for NULL with %.0s..%.5s; UCRT and clibc print truncated "(null)".
            if (sarg == NULL && prec >= 0 && prec < 6) {
                i--;
                continue;
            }
#endif
            int ret = snprintf(cap ? buf : NULL, (size_t)cap, fmt, sarg);
            emit_case(f, cap, fmt, 0, 1, sarg, ret, cap ? buf : "");
        } else {
            // char or %p or %%
            if ((r & 1) == 0) {
                int ch = 32 + (int)((r >> 28) % 95);
                if (width >= 0) snprintf(fmt, sizeof(fmt), "%%%s%dc", (strchr(fl, '-') ? "-" : ""), width);
                else snprintf(fmt, sizeof(fmt), "%%c");
                int ret = snprintf(cap ? buf : NULL, (size_t)cap, fmt, ch);
                emit_case(f, cap, fmt, (uint64_t)(uint8_t)ch, 0, NULL, ret, cap ? buf : "");
            } else {
                uint64_t pv = ((r & 2) == 0) ? 0ULL : (next_u64() & 0x00007fffffffffffULL);
                if (width >= 0) snprintf(fmt, sizeof(fmt), "%%%s%dp", (strchr(fl, '-') ? "-" : ""), width);
                else snprintf(fmt, sizeof(fmt), "%%p");
                int ret = snprintf(cap ? buf : NULL, (size_t)cap, fmt, (void*)(uintptr_t)pv);
                emit_case(f, cap, fmt, pv, 0, NULL, ret, cap ? buf : "");
            }
        }
    }
    fclose(f);
    return 0;
}
