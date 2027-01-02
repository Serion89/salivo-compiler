/* SPDX-License-Identifier: FSL-1.1-ALv2 */
/* Desktop windows on Linux: the X11 protocol spoken directly over its socket.
 *
 * Included by salivo_gfx_linux.inc. Used when DISPLAY is set (X11 desktops, and Wayland desktops through XWayland);
 * without a desktop the process takes the whole screen as before. No library is needed, so static (musl) programs
 * work too. The window shares the software rasterizer: g_lx.bb is the back buffer, in shared memory (MIT-SHM) when
 * the server can map it; otherwise only the rows that changed are sent.
 * Typed text covers every layout whose keys give characters; dead keys and input methods are not supported.
 */

#include <sys/ipc.h>
#include <sys/shm.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <arpa/inet.h>

enum { XA_PROTOCOLS, XA_DELETE, XA_PING, XA_NAME, XA_UTF8, XA_STATE, XA_MAXH, XA_MAXV, XA_FULL, XA_HIDDEN,
       XA_CHANGE, XA_ACTIVE, XA_COUNT };
static const char* const x_atom_names[XA_COUNT] = { "WM_PROTOCOLS", "WM_DELETE_WINDOW", "_NET_WM_PING", "_NET_WM_NAME",
    "UTF8_STRING", "_NET_WM_STATE", "_NET_WM_STATE_MAXIMIZED_HORZ", "_NET_WM_STATE_MAXIMIZED_VERT",
    "_NET_WM_STATE_FULLSCREEN", "_NET_WM_STATE_HIDDEN", "WM_CHANGE_STATE", "_NET_ACTIVE_WINDOW" };

static struct {
    int fd, dead;
    uint32_t seq;                       /* requests sent */
    uint32_t rid_base, rid_mask, rid_next;
    uint32_t root, win, gc, root_visual, visual, cmap, back;
    int screen_w, screen_h;
    uint32_t atom[XA_COUNT];
    size_t max_req;
    uint8_t* in; size_t in_n, in_cap;   /* received, not handled */
    uint8_t* out; size_t out_n, out_cap;
    uint8_t* reply; size_t reply_cap;   /* the reply x_reply returned last */
    int err_code; uint32_t err_seq;     /* the last error and its request */
    int shm_op, shm_event, shm_id, shm_busy;
    uint32_t shm_seg;
    size_t bb_bytes;
    int bb_shm;
    uint64_t* rows; int rows_h;         /* hashes of the rows the server has (without shared memory) */
    uint32_t* keys; int key_min, key_n, key_per;
    int mapped, minimized, focused, fullscreen, maximized, scale, x, y;
    int new_w, new_h;                   /* size reported by the server, taken over between frames */
    int valid, expose, remap, restate;  /* frame in bb is complete; redraw; read the keyboard again; read the window state again */
} g_x = { .fd = -1 };

/* ---------- bytes ---------- */

static uint16_t x_g16(const uint8_t* p) { uint16_t v; memcpy(&v, p, 2); return v; }
static uint32_t x_g32(const uint8_t* p) { uint32_t v; memcpy(&v, p, 4); return v; }
static void x_p16(uint8_t* p, int v) { uint16_t u = (uint16_t)v; memcpy(p, &u, 2); }
static void x_p32(uint8_t* p, uint32_t v) { memcpy(p, &v, 4); }

static void x_lost(void) {
    if (g_x.dead) return;
    g_x.dead = 1;
    g_x.out_n = 0;
    g_x.shm_busy = 0;
    lx_push(1, 0, 0, 0, 0, 0);          /* the desktop is gone: ask the program to close */
}

/* Takes what has arrived; waits up to ms for the first byte. 1 when something came. */
static int x_fill(int ms) {
    int got = 0;
    while (!g_x.dead) {
        struct pollfd p = { g_x.fd, POLLIN, 0 };
        int r = poll(&p, 1, got ? 0 : ms);
        if (r < 0 && errno == EINTR) continue;
        if (r <= 0) break;
        if (g_x.in_cap - g_x.in_n < 4096) {
            size_t cap = g_x.in_cap ? g_x.in_cap * 2 : 16384;
            uint8_t* n = (uint8_t*)realloc(g_x.in, cap);
            if (!n) { x_lost(); break; }
            g_x.in = n; g_x.in_cap = cap;
        }
        ssize_t n = recv(g_x.fd, g_x.in + g_x.in_n, g_x.in_cap - g_x.in_n, 0);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) { x_lost(); break; }
        g_x.in_n += (size_t)n;
        got = 1;
    }
    return got;
}

/* Sends bytes. It also reads while the server is not ready, so that the two cannot wait for each other. */
static void x_send(const uint8_t* b, size_t n) {
    while (n && !g_x.dead) {
        ssize_t k = send(g_x.fd, b, n, MSG_NOSIGNAL | MSG_DONTWAIT);
        if (k > 0) { b += k; n -= (size_t)k; continue; }
        if (k < 0 && errno == EINTR) continue;
        if (k < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) {
            struct pollfd p = { g_x.fd, POLLIN | POLLOUT, 0 };
            poll(&p, 1, 1000);
            if (p.revents & POLLIN) x_fill(0);
            continue;
        }
        x_lost();
    }
}

static void x_flush(void) {
    size_t n = g_x.out_n;
    g_x.out_n = 0;
    if (n) x_send(g_x.out, n);
}

/* A zeroed request of `words` 4-byte words with its header filled in. The pointer is valid until the next call. */
static uint8_t* x_req(int op, int data, size_t words) {
    static uint8_t spare[1024];
    size_t n = words * 4;
    if (g_x.out_n + n > g_x.out_cap) {
        if (g_x.out_n) x_flush();
        if (n > g_x.out_cap) {
            size_t cap = n < 8192 ? 8192 : n;
            uint8_t* o = (uint8_t*)realloc(g_x.out, cap);
            if (!o) { x_lost(); memset(spare, 0, sizeof spare); return spare; }
            g_x.out = o; g_x.out_cap = cap;
        }
    }
    uint8_t* p = g_x.out + g_x.out_n;
    memset(p, 0, n);
    p[0] = (uint8_t)op; p[1] = (uint8_t)data; x_p16(p + 2, (int)words);
    g_x.out_n += n;
    g_x.seq++;
    return p;
}

static int x_poll_fd(void) { return g_x.dead ? -1 : g_x.fd; }

static uint32_t x_id(void) {
    uint32_t low = g_x.rid_mask & (0u - g_x.rid_mask);
    return g_x.rid_base | (g_x.rid_next++ * low & g_x.rid_mask);
}

/* ---------- events ---------- */

static int x_latin2(int c) {            /* ISO 8859-2, 0xA1..0xFF */
    static const uint16_t t[] = {
        0x104,0x2D8,0x141,0xA4,0x13D,0x15A,0xA7,0xA8,0x160,0x15E,0x164,0x179,0xAD,0x17D,0x17B,0xB0,0x105,0x2DB,0x142,0xB4,0x13E,0x15B,0x2C7,0xB8,
        0x161,0x15F,0x165,0x17A,0x2DD,0x17E,0x17C,0x154,0xC1,0xC2,0x102,0xC4,0x139,0x106,0xC7,0x10C,0xC9,0x118,0xCB,0x11A,0xCD,0xCE,0x10E,0x110,
        0x143,0x147,0xD3,0xD4,0x150,0xD6,0xD7,0x158,0x16E,0xDA,0x170,0xDC,0xDD,0x162,0xDF,0x155,0xE1,0xE2,0x103,0xE4,0x13A,0x107,0xE7,0x10D,
        0xE9,0x119,0xEB,0x11B,0xED,0xEE,0x10F,0x111,0x144,0x148,0xF3,0xF4,0x151,0xF6,0xF7,0x159,0x16F,0xFA,0x171,0xFC,0xFD,0x163,0x2D9 };
    return c >= 0xA1 && c <= 0xFF ? t[c - 0xA1] : 0;
}

/* The character a key symbol types, 0 for none */
static int x_unicode(uint32_t k) {
    static const uint16_t cyr[32] = { 0x44E,0x430,0x431,0x446,0x434,0x435,0x444,0x433,0x445,0x438,0x439,0x43A,0x43B,0x43C,0x43D,0x43E,
                                      0x43F,0x44F,0x440,0x441,0x442,0x443,0x436,0x432,0x44C,0x44B,0x437,0x448,0x44D,0x449,0x447,0x44A };
    if ((k >= 0x20 && k <= 0x7E) || (k >= 0xA0 && k <= 0xFF)) return (int)k;
    if (k >= 0x1000100 && k <= 0x110FFFF) return (int)(k - 0x1000000);
    if (k >= 0x1A1 && k <= 0x1FF) return x_latin2((int)k - 0x100);
    if (k >= 0x6C0 && k <= 0x6DF) return cyr[k - 0x6C0];
    if (k >= 0x6E0 && k <= 0x6FF) return cyr[k - 0x6E0] - (cyr[k - 0x6E0] >= 0x430 ? 32 : 0);
    if (k >= 0x7C1 && k <= 0x7D9) return (int)(k < 0x7D2 ? k - 0x7C1 + 0x391 : k == 0x7D2 ? 0x3A3 : k - 0x7D4 + 0x3A4);
    if (k >= 0x7E1 && k <= 0x7F9) return (int)(k < 0x7F2 ? k - 0x7E1 + 0x3B1 : k == 0x7F2 ? 0x3C3 : k == 0x7F3 ? 0x3C2 : k - 0x7F4 + 0x3C4);
    if (k >= 0xFFAA && k <= 0xFFB9) return (int)(k - 0xFF80);   /* number pad */
    switch (k) {
    case 0xFF80: return ' '; case 0xFFBD: return '=';
    case 0x6A3: return 0x451; case 0x6B3: return 0x401; case 0x6A4: return 0x454; case 0x6B4: return 0x404;
    case 0x6A6: return 0x456; case 0x6B6: return 0x406; case 0x6A7: return 0x457; case 0x6B7: return 0x407;
    case 0x6AD: return 0x491; case 0x6BD: return 0x490; case 0x6AE: return 0x45E; case 0x6BE: return 0x40E;
    case 0x2A9: return 0x130; case 0x2AB: return 0x11E; case 0x2B9: return 0x131; case 0x2BB: return 0x11F;
    case 0x13BC: return 0x152; case 0x13BD: return 0x153; case 0x13BE: return 0x178; case 0x20AC: return 0x20AC;
    default: return 0;
    }
}

static int x_vk(uint32_t k, int code) {
    if (k >= 'a' && k <= 'z') return (int)k - 32;
    if ((k >= 'A' && k <= 'Z') || (k >= '0' && k <= '9') || k == ' ') return (int)k;
    if (k >= 0xFFBE && k <= 0xFFC9) return 112 + (int)(k - 0xFFBE);          /* F1..F12 */
    if (k >= 0xFFB0 && k <= 0xFFB9) return 0x60 + (int)(k - 0xFFB0);
    switch (k) {
    case 0xFF08: return 8; case 0xFF09: case 0xFE20: return 9; case 0xFF0D: case 0xFF8D: return 13; case 0xFF1B: return 27;
    case 0xFF50: case 0xFF95: return 36; case 0xFF51: case 0xFF96: return 37; case 0xFF52: case 0xFF97: return 38;
    case 0xFF53: case 0xFF98: return 39; case 0xFF54: case 0xFF99: return 40; case 0xFF55: case 0xFF9A: return 33;
    case 0xFF56: case 0xFF9B: return 34; case 0xFF57: case 0xFF9C: return 35; case 0xFF63: case 0xFF9E: return 45;
    case 0xFFFF: case 0xFF9F: return 46; case 0xFF61: return 0x2C; case 0xFF67: return 0x5D; case 0xFF7F: return 0x90; case 0xFF14: return 0x91;
    case 0xFFE1: case 0xFFE2: return 16; case 0xFFE3: case 0xFFE4: return 17; case 0xFFE5: return 20;
    case 0xFFE9: case 0xFFEA: case 0xFE03: return 18; case 0xFFEB: return 0x5B; case 0xFFEC: return 0x5C;
    case 0xFFAA: return 0x6A; case 0xFFAB: return 0x6B; case 0xFFAD: return 0x6D; case 0xFFAE: return 0x6E; case 0xFFAF: return 0x6F;
    case '-': return 0xBD; case '=': return 0xBB; case '[': return 0xDB; case ']': return 0xDD; case ';': return 0xBA;
    case '\'': return 0xDE; case '`': return 0xC0; case '\\': return 0xDC; case ',': return 0xBC; case '.': return 0xBE; case '/': return 0xBF;
    default: return lx_vk(code - 8);    /* other scripts and symbols: the key at that place of a US keyboard */
    }
}

static uint32_t x_sym(int code, int i) {
    int k = code - g_x.key_min;
    return k >= 0 && k < g_x.key_n && i < g_x.key_per ? g_x.keys[k * g_x.key_per + i] : 0;
}

static int x_typed(int code, int state) {
    int base = 0;
    if (((state >> 13) & 3) && (x_sym(code, 2) || x_sym(code, 3))) base = 2;
    if ((state & 0x80) && x_sym(code, 4)) base = 4;                          /* AltGr */
    uint32_t lo = x_sym(code, base), hi = x_sym(code, base + 1);
    int shift = state & 1;
    if (lo >= 0xFF95 && lo <= 0xFF9F) { if (state & 0x10) shift = !shift; }  /* number pad with Num Lock */
    else if (state & 2) {
        int a = x_unicode(lo), b = x_unicode(hi);
        if (a > 64 && b > 64 && a != b && ((a >= 'a' && a <= 'z') || a >= 0xC0)) shift = !shift;
    }
    uint32_t k = shift && hi ? hi : lo;
    int c = x_unicode(k);
    if (shift && !hi && c >= 'a' && c <= 'z') c -= 32;
    switch (k) { case 0xFF0D: case 0xFF8D: return 13; case 0xFF08: return 8; case 0xFF09: return 9; case 0xFF1B: return 27; }
    if (state & 4) {                    /* Ctrl */
        if (c >= 'a' && c <= 'z') return c - 'a' + 1;
        if (c >= 'A' && c <= 'Z') return c - 'A' + 1;
        return 0;
    }
    return state & 8 ? 0 : c;           /* Alt types nothing */
}

static void x_release_input(void) {
    for (int k = 0; k < 256; k++) if (g_lkeys[k]) { g_lkeys[k] = 0; lx_push(6, k, 0, 0, 0, 0); }
    for (int b = 1; b <= 3; b++) if (g_lbuttons & (1LL << b)) lx_push(10, b, 0, 0, g_lmx, g_lmy);
    g_lbuttons = 0;
}

static void x_mouse(const uint8_t* e) { g_lmx = (int16_t)x_g16(e + 24); g_lmy = (int16_t)x_g16(e + 26); }

static void x_event(const uint8_t* e) {
    int t = e[0] & 127, code = e[1];
    if (g_x.shm_event && t == g_x.shm_event) { g_x.shm_busy = 0; return; }
    switch (t) {
    case 2: case 3: {                   /* KeyPress, KeyRelease */
        int vk = x_vk(x_sym(code, 0), code);
        if (t == 3) {
            /* a held key arrives as release and press with one time stamp: that is a repeat, not a release */
            size_t at = (size_t)(e - g_x.in) + 32;
            if (g_x.in_n < at + 32) x_fill(0);
            e = g_x.in + at - 32;
            if (g_x.in_n >= at + 32 && (g_x.in[at] & 127) == 2 && g_x.in[at + 1] == code && x_g32(g_x.in + at + 4) == x_g32(e + 4)) return;
            if (vk) { g_lkeys[vk] = 0; lx_push(6, vk, code - 8, 0, 0, 0); }
            return;
        }
        if (vk) { lx_push(5, vk, code - 8, g_lkeys[vk], 0, 0); g_lkeys[vk] = 1; }
        int c = x_typed(code, x_g16(e + 28));
        if (c) lx_push(7, c, 0, 0, 0, 0);
        return;
    }
    case 4: case 5: {                   /* ButtonPress, ButtonRelease */
        x_mouse(e);
        if (code == 4 || code == 5) { if (t == 4) lx_push(11, code == 4 ? 120 : -120, 0, 0, g_lmx, g_lmy); return; }
        if (code < 1 || code > 3) return;
        int b = code == 2 ? 3 : code == 3 ? 2 : 1;
        if (t == 4) g_lbuttons |= 1LL << b; else g_lbuttons &= ~(1LL << b);
        lx_push(t == 4 ? 9 : 10, b, 0, 0, g_lmx, g_lmy);
        return;
    }
    case 6: {                           /* MotionNotify: only the newest position of a run counts */
        x_mouse(e);
        LxEvent* last = g_levcount ? &g_levq[(g_levhead + g_levcount - 1) % LX_EVQ] : 0;
        if (last && last->type == 8) { last->x = g_lmx; last->y = g_lmy; }
        else lx_push(8, 0, 0, 0, g_lmx, g_lmy);
        return;
    }
    case 9: case 10:                    /* FocusIn, FocusOut; grabs of the window manager do not count */
        if (e[8] == 1 || e[8] == 2 || code >= 5 || g_x.focused == (t == 9)) return;
        g_x.focused = t == 9;
        if (t == 10) x_release_input();
        lx_push(4, t == 9, 0, 0, 0, 0);
        return;
    case 12: g_x.expose = 1; return;
    case 17: if (x_g32(e + 8) == g_x.win) x_lost(); return;   /* another program destroyed the window */
    case 18: case 19:                   /* UnmapNotify, MapNotify */
        if (x_g32(e + 8) != g_x.win || !g_lw.shown || g_x.minimized == (t == 18)) return;
        g_x.minimized = t == 18;
        lx_push(2, g_lx.w, g_lx.h, t == 18 ? 1 : g_x.maximized ? 2 : 0, 0, 0);
        return;
    case 22:                            /* ConfigureNotify; only the window manager's own one has screen coordinates */
        if (x_g32(e + 8) != g_x.win) return;
        g_x.new_w = x_g16(e + 20); g_x.new_h = x_g16(e + 22);
        if (e[0] & 128) {
            int x = (int16_t)x_g16(e + 16), y = (int16_t)x_g16(e + 18);
            if (x != g_x.x || y != g_x.y) { g_x.x = x; g_x.y = y; lx_push(3, 0, 0, 0, x, y); }
        }
        return;
    case 28: if (x_g32(e + 8) == g_x.atom[XA_STATE]) g_x.restate = 1; return;
    case 33:
        if (x_g32(e + 8) != g_x.atom[XA_PROTOCOLS]) return;
        if (x_g32(e + 12) == g_x.atom[XA_DELETE]) lx_push(1, 0, 0, 0, 0, 0);
        else if (x_g32(e + 12) == g_x.atom[XA_PING]) {
            uint8_t back[32];
            memcpy(back, e, 32);
            back[0] = 33;
            x_p32(back + 4, g_x.root);
            uint8_t* r = x_req(25, 0, 11);
            x_p32(r + 4, g_x.root); x_p32(r + 8, 0x180000); memcpy(r + 12, back, 32);
        }
        return;
    case 34: if (e[4] != 2) g_x.remap = 1; return;   /* MappingNotify */
    }
}

/* Handles the first complete packet. 0: none, 1: event or error, 2: a reply (moved to g_x.reply). */
static int x_packet(void) {
    if (g_x.in_n < 32) return 0;
    int t = g_x.in[0];
    size_t n = 32;
    if (t == 1 || (t & 127) == 35) n += (size_t)x_g32(g_x.in + 4) * 4;
    if (g_x.in_n < n) return 0;
    if (t == 1) {
        if (n > g_x.reply_cap) {
            uint8_t* r = (uint8_t*)realloc(g_x.reply, n);
            if (!r) { x_lost(); return 0; }
            g_x.reply = r; g_x.reply_cap = n;
        }
        memcpy(g_x.reply, g_x.in, n);
    } else if (t == 0) { g_x.err_code = g_x.in[1]; g_x.err_seq = x_g16(g_x.in + 2); }
    else x_event(g_x.in);
    g_x.in_n -= n;
    memmove(g_x.in, g_x.in + n, g_x.in_n);
    return t == 1 ? 2 : 1;
}

/* The reply to the request sent last (only one may be outstanding), 0 after an error or 5 seconds of silence */
static uint8_t* x_reply(void) {
    uint16_t want = (uint16_t)g_x.seq;
    x_flush();
    long long end = salivo_sys_time_us() + 5000000;
    g_x.err_code = 0;
    while (!g_x.dead) {
        int r = x_packet();
        if (r == 2 && x_g16(g_x.reply + 2) == want) return g_x.reply;
        if (r == 1 && g_x.err_code && (uint16_t)g_x.err_seq == want) return 0;
        if (r) continue;
        long long left = end - salivo_sys_time_us();
        if (left <= 0) return 0;
        x_fill((int)(left / 1000) + 1);
    }
    return 0;
}

/* A property; its value starts at byte 32. 0 also when the server names more values than it sent. */
static uint8_t* x_property(uint32_t win, uint32_t prop, size_t bytes) {
    uint8_t* r = x_req(20, 0, 6);
    x_p32(r + 4, win); x_p32(r + 8, prop); x_p32(r + 20, (uint32_t)(bytes / 4));
    r = x_reply();
    if (r && (uint64_t)x_g32(r + 16) * (r[1] / 8) > (uint64_t)x_g32(r + 4) * 4) return 0;
    return r;
}

static void x_set_property(uint32_t prop, uint32_t type, int format, const void* data, size_t count) {
    size_t bytes = count * (size_t)(format / 8);
    uint8_t* r = x_req(18, 0, 6 + (bytes + 3) / 4);
    x_p32(r + 4, g_x.win); x_p32(r + 8, prop); x_p32(r + 12, type); r[16] = (uint8_t)format; x_p32(r + 20, (uint32_t)count);
    if (r == g_x.out + g_x.out_n - 24 - (bytes + 3) / 4 * 4) memcpy(r + 24, data, bytes);
}

/* A message to the window manager about this window */
static void x_ask_wm(int atom, uint32_t a, uint32_t b, uint32_t c, uint32_t d) {
    uint8_t* r = x_req(25, 0, 11);
    x_p32(r + 4, g_x.root); x_p32(r + 8, 0x180000);
    uint8_t* e = r + 12;
    e[0] = 33; e[1] = 32;
    x_p32(e + 4, g_x.win); x_p32(e + 8, g_x.atom[atom]); x_p32(e + 12, a); x_p32(e + 16, b); x_p32(e + 20, c); x_p32(e + 24, d);
    x_flush();
}

static void x_read_keys(void) {
    uint8_t* r = x_req(101, 0, 2);
    r[4] = (uint8_t)g_x.key_min; r[5] = (uint8_t)g_x.key_n;
    r = x_reply();
    if (!r || !r[1]) return;
    size_t n = (size_t)r[1] * (size_t)g_x.key_n * 4;
    if ((size_t)x_g32(r + 4) * 4 < n) return;
    uint32_t* k = (uint32_t*)malloc(n);
    if (!k) return;
    memcpy(k, r + 32, n);
    free(g_x.keys);
    g_x.keys = k; g_x.key_per = r[1];
}

static void x_read_state(void) {
    uint8_t* r = x_property(g_x.win, g_x.atom[XA_STATE], 128);
    if (!r || r[1] != 32) return;
    int hidden = 0, max = 0, full = 0;
    uint32_t n = x_g32(r + 16);
    for (uint32_t i = 0; i < n && i < 32; i++) {
        uint32_t a = x_g32(r + 32 + i * 4);
        if (a == g_x.atom[XA_HIDDEN]) hidden = 1;
        if (a == g_x.atom[XA_MAXH] || a == g_x.atom[XA_MAXV]) max++;
        if (a == g_x.atom[XA_FULL]) full = 1;
    }
    g_x.fullscreen = full;
    if (hidden == g_x.minimized && (max == 2) == g_x.maximized) return;
    g_x.minimized = hidden; g_x.maximized = max == 2;
    lx_push(2, g_lx.w, g_lx.h, hidden ? 1 : g_x.maximized ? 2 : 0, 0, 0);
}

/* ---------- picture ---------- */

static void x_drop_buffer(void) {
    if (g_x.bb_shm) {
        if (!g_x.dead) { uint8_t* r = x_req(g_x.shm_op, 2, 2); x_p32(r + 4, g_x.shm_seg); }
        shmdt(g_lx.bb);
    } else free(g_lx.bb);
    g_lx.bb = 0; g_x.bb_shm = 0; g_x.bb_bytes = 0; g_x.shm_busy = 0; g_x.valid = 0;
}

static int x_shm_buffer(size_t bytes) {
    if (!g_x.shm_op) return 0;
    int id = shmget(IPC_PRIVATE, bytes, IPC_CREAT | 0600);
    if (id < 0) return 0;
    void* p = shmat(id, 0, 0);
    if (p == (void*)-1) { shmctl(id, IPC_RMID, 0); return 0; }
    g_x.shm_seg = x_id();
    uint8_t* r = x_req(g_x.shm_op, 1, 4);           /* ShmAttach */
    x_p32(r + 4, g_x.shm_seg); x_p32(r + 8, (uint32_t)id);
    uint32_t seq = g_x.seq;
    x_req(43, 0, 1);                                /* GetInputFocus: its reply comes after an error of the attach */
    uint16_t bad = 0;
    g_x.err_seq = 0;
    if (x_reply()) bad = (uint16_t)g_x.err_seq;
    shmctl(id, IPC_RMID, 0);                        /* gone with its last user, also after a crash */
    if (g_x.dead || (bad && bad == (uint16_t)seq)) { shmdt(p); g_x.shm_op = 0; return 0; }   /* a server on another machine or in another container */
    g_lx.bb = (uint32_t*)p; g_x.bb_shm = 1; g_x.bb_bytes = bytes;
    return 1;
}

/* A back buffer for w x h pixels. The old one stays when it fits and is not much too large. */
static int x_buffer(int w, int h) {
    size_t need = (size_t)w * (size_t)h * 4;
    g_lx.w = w; g_lx.h = h;
    g_x.valid = 0;
    free(g_x.rows);
    g_x.rows = 0;
    if (g_lx.bb && need <= g_x.bb_bytes && need * 2 >= g_x.bb_bytes) return 1;
    size_t cap = (need + need / 8 + 65535) & ~(size_t)65535;      /* dragging an edge must not allocate at every step */
    if (g_lx.bb) x_drop_buffer();
    if (x_shm_buffer(cap)) return 1;
    g_lx.bb = (uint32_t*)calloc(1, cap);
    g_x.bb_bytes = cap;
    return g_lx.bb != 0;
}

static void x_put_rows(int y, int n) {
    size_t row = (size_t)g_lx.w * 4;
    if (g_x.max_req < 24 + row) return;
    int most = (int)((g_x.max_req - 24) / row);
    while (n > 0 && !g_x.dead) {
        int k = n < most ? n : most;
        uint8_t head[24];
        memset(head, 0, sizeof head);
        head[0] = 72; head[1] = 2;
        x_p16(head + 2, (int)(6 + row * (size_t)k / 4));
        x_p32(head + 4, g_x.win); x_p32(head + 8, g_x.gc); x_p16(head + 12, g_lx.w); x_p16(head + 14, k); x_p16(head + 18, y); head[21] = 24;
        g_x.seq++;
        x_send(head, sizeof head);
        x_send((const uint8_t*)(g_lx.bb + (size_t)y * g_lx.w), row * (size_t)k);
        y += k; n -= k;
    }
}

/* Shows the back buffer; all sends every row even when the server should have it */
static void x_put(int all) {
    if (!g_x.mapped || g_x.dead) return;
    /* new area of a growing window shows the color of the lower right corner until the next frame */
    uint32_t back = g_lx.bb[(size_t)g_lx.w * g_lx.h - 1] & 0xFFFFFF;
    if (back != g_x.back) {
        uint8_t* r = x_req(2, 0, 4);
        x_p32(r + 4, g_x.win); x_p32(r + 8, 2); x_p32(r + 12, back);
        g_x.back = back;
    }
    if (g_x.bb_shm) {
        uint8_t* r = x_req(g_x.shm_op, 3, 10);
        x_p32(r + 4, g_x.win); x_p32(r + 8, g_x.gc);
        x_p16(r + 12, g_lx.w); x_p16(r + 14, g_lx.h); x_p16(r + 20, g_lx.w); x_p16(r + 22, g_lx.h);
        r[28] = 24; r[29] = 2; r[30] = 1; x_p32(r + 32, g_x.shm_seg);
        g_x.shm_busy = 1;
        x_flush();
        return;
    }
    x_flush();
    if (!g_x.rows) { g_x.rows = (uint64_t*)calloc((size_t)g_lx.h, 8); all = 1; }
    int from = -1;
    for (int y = 0; y <= g_lx.h; y++) {
        int send = 0;
        if (y < g_lx.h) {
            uint64_t v = 1469598103934665603ull;
            const uint32_t* p = g_lx.bb + (size_t)y * g_lx.w;
            for (int x = 0; x < g_lx.w; x++) v = (v ^ p[x]) * 1099511628211ull;
            send = all || !g_x.rows || g_x.rows[y] != v;
            if (g_x.rows) g_x.rows[y] = v;
        }
        if (send && from < 0) from = y;
        if (!send && from >= 0) { x_put_rows(from, y - from); from = -1; }
    }
}

/* Everything the server has sent, and what follows from it. Not inside a frame: the back buffer may change.
 * A question to the server (state, keyboard, new buffer) and a full socket also read what comes along with the answer.
 * The caller waits on the socket next, so nothing complete may stay behind: repeat until all of it is handled. */
static void x_pump(int ms) {
    x_flush();
    while (x_packet()) {}
    x_fill(ms);
    for (;;) {
        while (x_packet()) {}
        if (g_x.dead || g_lw.in_frame) return;
        if (g_x.remap) { g_x.remap = 0; x_read_keys(); continue; }
        if (g_x.restate) { g_x.restate = 0; x_read_state(); continue; }
        if (g_x.new_w > 0 && g_x.new_h > 0 && (g_x.new_w != g_lx.w || g_x.new_h != g_lx.h)) {
            if (!x_buffer(g_x.new_w, g_x.new_h)) { g_lx.w = g_lx.h = 0; x_lost(); return; }   /* no memory: a last frame draws nothing */
            lx_push(2, g_lx.w, g_lx.h, g_x.maximized ? 2 : 0, 0, 0);
            continue;
        }
        if (g_x.expose) { g_x.expose = 0; if (g_x.valid && !g_x.shm_busy) x_put(1); else g_x.expose = g_x.valid; }
        x_flush();
        if (!x_packet()) return;
    }
}

/* The server may still read the shared back buffer: wait before drawing into it */
static void x_frame_wait(void) {
    long long end = salivo_sys_time_us() + 200000;
    while (g_x.shm_busy && !g_x.dead && salivo_sys_time_us() < end) {
        x_flush();
        if (!x_packet()) x_fill(10);
    }
    g_x.shm_busy = 0;
}

/* ---------- connection ---------- */

/* The access cookie for display number dpy (16 bytes), 0 when there is none */
static int x_cookie(const char* dpy, uint8_t* out) {
    char path[1024], host[256] = "";
    const char* f = getenv("XAUTHORITY");
    if (f && *f) snprintf(path, sizeof path, "%s", f);
    else if ((f = getenv("HOME"))) snprintf(path, sizeof path, "%s/.Xauthority", f);
    else return 0;
    FILE* in = fopen(path, "rb");
    if (!in) return 0;
    gethostname(host, sizeof host - 1);
    int best = 0;
    uint8_t h[2], field[4][1024];
    while (fread(h, 1, 2, in) == 2) {
        int family = h[0] << 8 | h[1], len[4], ok = 1;
        for (int i = 0; i < 4 && ok; i++) {
            if (fread(h, 1, 2, in) != 2) { ok = 0; break; }
            len[i] = h[0] << 8 | h[1];
            if (len[i] > 1023 || fread(field[i], 1, (size_t)len[i], in) != (size_t)len[i]) { ok = 0; break; }
            field[i][len[i]] = 0;
        }
        if (!ok) break;
        if (strcmp((char*)field[2], "MIT-MAGIC-COOKIE-1") || len[3] != 16 || (len[1] && strcmp((char*)field[1], dpy))) continue;
        int score = family == 65535 || (family == 256 && !strcmp((char*)field[0], host)) ? 2 : 1;
        if (score > best) { best = score; memcpy(out, field[3], 16); }
    }
    fclose(in);
    return best > 0;
}

static int x_socket(const char* display, char* num, size_t cap) {
    const char* colon = strrchr(display, ':');
    if (!colon || colon[1] < '0' || colon[1] > '9') return -1;
    size_t n = strspn(colon + 1, "0123456789");
    if (n >= cap) return -1;
    memcpy(num, colon + 1, n); num[n] = 0;
    size_t hl = (size_t)(colon - display);
    if (hl == 0 || (hl == 4 && !strncmp(display, "unix", 4))) {
        for (int abstract = 1; abstract >= 0; abstract--) {
            struct sockaddr_un a;
            memset(&a, 0, sizeof a);
            a.sun_family = AF_UNIX;
            int k = snprintf(a.sun_path + abstract, sizeof a.sun_path - 1, "/tmp/.X11-unix/X%s", num);
            int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
            if (fd < 0) return -1;
            socklen_t len = (socklen_t)(offsetof(struct sockaddr_un, sun_path) + (size_t)k + 1);
            if (connect(fd, (struct sockaddr*)&a, len) == 0) return fd;
            close(fd);
        }
        return -1;
    }
    /* ssh -X gives localhost:10.0; other machines by number only */
    char host[64];
    if (hl >= sizeof host) return -1;
    memcpy(host, display, hl); host[hl] = 0;
    struct sockaddr_in a;
    memset(&a, 0, sizeof a);
    a.sin_family = AF_INET;
    a.sin_port = htons((uint16_t)(6000 + atoi(num)));
    if (inet_pton(AF_INET, strcmp(host, "localhost") ? host : "127.0.0.1", &a.sin_addr) != 1) return -1;
    int fd = socket(AF_INET, SOCK_STREAM | SOCK_CLOEXEC, 0);
    if (fd < 0) return -1;
    if (connect(fd, (struct sockaddr*)&a, sizeof a) != 0) { close(fd); return -1; }
    int one = 1;
    setsockopt(fd, IPPROTO_TCP, TCP_NODELAY, &one, sizeof one);
    return fd;
}

static void x_close(void) {
    if (g_x.fd < 0) return;
    x_flush();
    if (g_x.bb_shm) shmdt(g_lx.bb); else free(g_lx.bb);
    g_lx.bb = 0;
    close(g_x.fd);
    free(g_x.in); free(g_x.out); free(g_x.reply); free(g_x.keys); free(g_x.rows);
    memset(&g_x, 0, sizeof g_x);
    g_x.fd = -1;
}

static int x_handshake(const char* num) {
    uint8_t m[48], cookie[16];
    memset(m, 0, sizeof m);
    int have = x_cookie(num, cookie);
    m[0] = 'l'; x_p16(m + 2, 11);
    if (have) { x_p16(m + 6, 18); x_p16(m + 8, 16); memcpy(m + 12, "MIT-MAGIC-COOKIE-1", 18); memcpy(m + 32, cookie, 16); }
    x_send(m, have ? 48 : 12);
    size_t need = 8;
    long long end = salivo_sys_time_us() + 5000000;
    while (g_x.in_n < need) {
        if (g_x.dead || salivo_sys_time_us() > end) return 0;
        x_fill(100);
        if (g_x.in_n >= 8) need = 8 + (size_t)x_g16(g_x.in + 6) * 4;
    }
    const uint8_t* s = g_x.in;
    if (s[0] != 1 || need < 40) return 0;
    g_x.rid_base = x_g32(s + 12); g_x.rid_mask = x_g32(s + 16); g_x.rid_next = 1;
    g_x.max_req = (size_t)x_g16(s + 26) * 4;
    g_x.key_min = s[34]; g_x.key_n = s[35] - s[34] + 1;
    size_t at = 40 + (((size_t)x_g16(s + 24) + 3) & ~(size_t)3);
    int bpp = 0;
    for (int i = 0; i < s[29]; i++, at += 8) if (at + 8 <= need && s[at] == 24) bpp = s[at + 1];
    if (bpp != 32 || s[30] != 0 || !s[28] || at + 40 > need) return 0;    /* 32-bit little-endian pixels only */
    const uint8_t* c = s + at;
    g_x.root = x_g32(c); g_x.screen_w = x_g16(c + 20); g_x.screen_h = x_g16(c + 22); g_x.root_visual = x_g32(c + 32);
    int depths = c[39];
    at += 40;
    for (int d = 0; d < depths && at + 8 <= need; d++) {
        int n = x_g16(s + at + 2), depth = s[at];
        at += 8;
        for (int v = 0; v < n && at + 24 <= need; v++, at += 24) {
            const uint8_t* q = s + at;
            if (depth != 24 || q[4] != 4 || x_g32(q + 8) != 0xFF0000 || x_g32(q + 16) != 0xFF) continue;
            if (!g_x.visual || x_g32(q) == g_x.root_visual) g_x.visual = x_g32(q);
        }
    }
    g_x.in_n -= need;
    memmove(g_x.in, g_x.in + need, g_x.in_n);
    return g_x.visual != 0;
}

static uint8_t* x_extension(const char* name) {
    size_t n = strlen(name);
    uint8_t* r = x_req(98, 0, 2 + (n + 3) / 4);
    x_p16(r + 4, (int)n); memcpy(r + 8, name, n);
    r = x_reply();
    return r && r[8] ? r : 0;
}

static void x_title(const char* t) {
    size_t n = strlen(t);
    x_set_property(39, 31, 8, t, n);
    x_set_property(g_x.atom[XA_NAME], g_x.atom[XA_UTF8], 8, t, n);
    x_flush();
}

/* Connects and creates the (hidden) window; 0 when the desktop cannot be used */
static int x_open(const char* title, int w, int h) {
    char num[16];
    int fd = x_socket(getenv("DISPLAY"), num, sizeof num);
    if (fd < 0) return 0;
    g_x.fd = fd;
    if (!x_handshake(num)) { x_close(); return 0; }
    for (int i = 0; i < XA_COUNT; i++) {
        size_t n = strlen(x_atom_names[i]);
        uint8_t* r = x_req(16, 0, 2 + (n + 3) / 4);
        x_p16(r + 4, (int)n); memcpy(r + 8, x_atom_names[i], n);
        r = x_reply();
        if (!r) { x_close(); return 0; }
        g_x.atom[i] = x_g32(r + 8);
    }
    uint8_t* r = x_extension("MIT-SHM");
    if (r) { g_x.shm_op = r[9]; g_x.shm_event = r[10]; }
    x_read_keys();
    if (!g_x.keys) { x_close(); return 0; }
    /* the scale of the desktop is its text resolution: 96 is 100% */
    g_x.scale = 1000;
    r = x_property(g_x.root, 23, 65536);
    if (r && r[1] == 8) {
        size_t n = x_g32(r + 16);
        for (size_t i = 0; i + 9 < n; i++) {
            if (memcmp(r + 32 + i, "Xft.dpi:", 8) || (i && r[31 + i] != '\n')) continue;
            size_t k = i + 8;
            int v = 0;
            while (k < n && (r[32 + k] == ' ' || r[32 + k] == '\t')) k++;
            while (k < n && r[32 + k] >= '0' && r[32 + k] <= '9' && v < 10000) v = v * 10 + r[32 + k++] - '0';
            if (v >= 48 && v <= 768) g_x.scale = v * 1000 / 96;
        }
    }
    uint32_t cmap = 0;
    if (g_x.visual != g_x.root_visual) {
        cmap = x_id();
        r = x_req(78, 0, 4); x_p32(r + 4, cmap); x_p32(r + 8, g_x.root); x_p32(r + 12, g_x.visual);
    }
    uint32_t font = x_id(), cursor = x_id();
    r = x_req(45, 0, 5); x_p32(r + 4, font); x_p16(r + 8, 6); memcpy(r + 12, "cursor", 6);
    r = x_req(94, 0, 8); x_p32(r + 4, cursor); x_p32(r + 8, font); x_p32(r + 12, font); x_p16(r + 16, 68); x_p16(r + 18, 69);
    x_p16(r + 26, 65535); x_p16(r + 28, 65535); x_p16(r + 30, 65535);
    x_req(43, 0, 1);
    g_x.err_seq = 0;
    if (!x_reply() || g_x.err_seq) cursor = 0;      /* a server without the cursor font: keep the desktop's pointer */
    g_x.win = x_id();
    r = x_req(1, 24, (size_t)(8 + 4 + (cmap ? 1 : 0) + (cursor ? 1 : 0)));
    x_p32(r + 4, g_x.win); x_p32(r + 8, g_x.root); x_p16(r + 16, w); x_p16(r + 18, h); x_p16(r + 22, 1); x_p32(r + 24, g_x.visual);
    /* back pixel, border pixel, bit gravity (north-west: a resized window keeps its content), event mask */
    x_p32(r + 28, 2 | 8 | 16 | 2048 | (cmap ? 8192u : 0) | (cursor ? 16384u : 0));
    int at = 32;
    x_p32(r + at, 0); x_p32(r + at + 4, 0); x_p32(r + at + 8, 1);
    /* keys, buttons, pointer motion, exposure, structure, focus, property */
    x_p32(r + at + 12, 1 | 2 | 4 | 8 | 64 | 32768 | 131072 | 2097152 | 4194304);
    at += 16;
    if (cmap) { x_p32(r + at, cmap); at += 4; }
    if (cursor) x_p32(r + at, cursor);
    g_x.gc = x_id();
    r = x_req(55, 0, 4); x_p32(r + 4, g_x.gc); x_p32(r + 8, g_x.win);
    g_x.err_seq = 0;
    x_req(43, 0, 1);
    if (!x_reply() || g_x.err_seq) { x_close(); return 0; }
    x_set_property(g_x.atom[XA_PROTOCOLS], 4, 32, (uint32_t[]){ g_x.atom[XA_DELETE], g_x.atom[XA_PING] }, 2);
    extern char* program_invocation_short_name;
    char cls[256];
    int n = snprintf(cls, 120, "%s", program_invocation_short_name);
    if (n > 119) n = 119;
    memcpy(cls + n + 1, cls, (size_t)n + 1);
    x_set_property(67, 31, 8, cls, (size_t)n * 2 + 2);
    x_title(title);
    g_x.new_w = w; g_x.new_h = h;
    if (!x_buffer(w, h)) { x_close(); return 0; }
    g_lx.mode = 3; g_lx.fd = -1; g_lx.hz = 60; g_lx.bpp = 32;
    snprintf(g_lx.name, sizeof g_lx.name, "X11%s", g_x.bb_shm ? " shared memory" : "");
    return 1;
}

static void x_resize(int w, int h) {
    uint8_t* r = x_req(12, 0, 5);
    x_p32(r + 4, g_x.win); x_p16(r + 8, 4 | 8); x_p32(r + 12, (uint32_t)w); x_p32(r + 16, (uint32_t)h);
    x_flush();
    /* a hidden window has its new size at once, as on Windows; a shown one when the window manager agrees */
    if (!g_x.mapped) { g_x.new_w = w; g_x.new_h = h; }
}

static void x_move(int x, int y) {
    uint8_t* r = x_req(12, 0, 5);
    x_p32(r + 4, g_x.win); x_p16(r + 8, 1 | 2); x_p32(r + 12, (uint32_t)x); x_p32(r + 16, (uint32_t)y);
    x_flush();
}

static void x_show(int mode) {
    if (mode == 0) {
        if (!g_x.mapped) return;
        g_x.mapped = 0;
        uint8_t* r = x_req(10, 0, 2); x_p32(r + 4, g_x.win);
        r = x_req(25, 0, 11);           /* tells the window manager that it is hidden, not minimized */
        x_p32(r + 4, g_x.root); x_p32(r + 8, 0x180000); r[12] = 18; x_p32(r + 16, g_x.root); x_p32(r + 20, g_x.win);
        x_flush();
        return;
    }
    if (!g_x.mapped) {
        g_x.mapped = 1;
        uint8_t* r = x_req(8, 0, 2); x_p32(r + 4, g_x.win);
    }
    if (mode == 2) x_ask_wm(XA_CHANGE, 3, 0, 0, 0);
    else if (mode == 3) x_ask_wm(XA_STATE, 1, g_x.atom[XA_MAXH], g_x.atom[XA_MAXV], 1);
    else if (mode == 4) {
        if (g_x.minimized) { uint8_t* r = x_req(8, 0, 2); x_p32(r + 4, g_x.win); x_ask_wm(XA_ACTIVE, 1, 0, 0, 0); }
        else x_ask_wm(XA_STATE, 0, g_x.atom[XA_MAXH], g_x.atom[XA_MAXV], 1);
    } else if (mode == 5) x_ask_wm(XA_ACTIVE, 1, 0, 0, 0);
    x_flush();
}
