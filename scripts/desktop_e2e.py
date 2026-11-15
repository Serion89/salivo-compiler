# SPDX-License-Identifier: FSL-1.1-Apache-2.0
"""Real-desktop E2E driver for Stage 38.1/38.2 (Windows): finds a window by title, captures its
client area through the OS compositor (PrintWindow PW_RENDERFULLCONTENT, independent of the
program's own OpenGL read-back) and sends real OS input with SendInput."""
import ctypes, subprocess, threading, time
from ctypes import wintypes as W

u32, g32 = ctypes.WinDLL("user32", use_last_error=True), ctypes.WinDLL("gdi32")
try:
    u32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))  # physical pixels, like the runtime
except Exception:
    pass
u32.FindWindowW.restype = W.HWND
u32.GetDC.restype = W.HDC
g32.CreateCompatibleDC.restype = W.HDC
g32.CreateCompatibleBitmap.restype = W.HBITMAP
g32.CreateCompatibleDC.argtypes = [W.HDC]
g32.CreateCompatibleBitmap.argtypes = [W.HDC, ctypes.c_int, ctypes.c_int]
u32.GetDC.argtypes = [W.HWND]
for f in ("GetClientRect", "GetWindowRect"):
    getattr(u32, f).argtypes = [W.HWND, ctypes.POINTER(W.RECT)]
u32.ClientToScreen.argtypes = [W.HWND, ctypes.POINTER(W.POINT)]
u32.SetForegroundWindow.argtypes = [W.HWND]
u32.ShowWindow.argtypes = [W.HWND, ctypes.c_int]
u32.GetForegroundWindow.restype = W.HWND
g32.SelectObject.restype = W.HGDIOBJ
g32.SelectObject.argtypes = [W.HDC, W.HGDIOBJ]
u32.PrintWindow.argtypes = [W.HWND, W.HDC, W.UINT]
u32.ReleaseDC.argtypes = [W.HWND, W.HDC]
g32.DeleteDC.argtypes = [W.HDC]
g32.DeleteObject.argtypes = [W.HGDIOBJ]


class KEYBDINPUT(ctypes.Structure):
    _fields_ = [("wVk", W.WORD), ("wScan", W.WORD), ("dwFlags", W.DWORD), ("time", W.DWORD), ("dwExtraInfo", ctypes.c_size_t)]


class MOUSEINPUT(ctypes.Structure):
    _fields_ = [("dx", W.LONG), ("dy", W.LONG), ("mouseData", W.DWORD), ("dwFlags", W.DWORD), ("time", W.DWORD), ("dwExtraInfo", ctypes.c_size_t)]


class INPUT(ctypes.Structure):
    class _U(ctypes.Union):
        _fields_ = [("ki", KEYBDINPUT), ("mi", MOUSEINPUT), ("pad", ctypes.c_byte * 32)]
    _anonymous_ = ("u",)
    _fields_ = [("type", W.DWORD), ("u", _U)]


def _send(*inputs):
    arr = (INPUT * len(inputs))(*inputs)
    return u32.SendInput(len(inputs), arr, ctypes.sizeof(INPUT))


def key(vk, up=False):
    i = INPUT(type=1)
    i.ki = KEYBDINPUT(vk, u32.MapVirtualKeyW(vk, 0), 2 if up else 0, 0, 0)
    return i


def tap(vk):
    _send(key(vk), key(vk, True))


def text(ch):  # KEYEVENTF_UNICODE: arrives as WM_CHAR only
    a, b = INPUT(type=1), INPUT(type=1)
    a.ki = KEYBDINPUT(0, ord(ch), 4, 0, 0)
    b.ki = KEYBDINPUT(0, ord(ch), 4 | 2, 0, 0)
    _send(a, b)


def mouse(flags, data=0):
    i = INPUT(type=0)
    i.mi = MOUSEINPUT(0, 0, data & 0xFFFFFFFF, flags, 0, 0)
    return i


def client_to_screen(hwnd, x, y):
    p = W.POINT(x, y)
    u32.ClientToScreen(hwnd, ctypes.byref(p))
    return p.x, p.y


def click(hwnd, x, y):
    sx, sy = client_to_screen(hwnd, x, y)
    u32.SetCursorPos(sx, sy)
    time.sleep(0.05)
    _send(mouse(0x0002), mouse(0x0004))  # left down, left up


def wheel(delta):
    _send(mouse(0x0800, delta))


def alt_f4():
    _send(key(0x12), key(0x73), key(0x73, True), key(0x12, True))


def focus(hwnd):
    # A background process may not take the foreground directly; a synthetic Alt tap lifts the lock.
    for _ in range(5):
        _send(key(0x12), key(0x12, True))
        u32.ShowWindow(hwnd, 5)
        u32.SetForegroundWindow(hwnd)
        time.sleep(0.15)
        if u32.GetForegroundWindow() == hwnd:
            return True
    return False


def find(title, timeout=20.0):
    end = time.time() + timeout
    while time.time() < end:
        h = u32.FindWindowW(None, title)
        if h:
            return h
        time.sleep(0.05)
    return None


def capture(hwnd):
    """Client-area pixels as (width, height, get(x, y) -> 0xRRGGBB)."""
    r = W.RECT()
    u32.GetClientRect(hwnd, ctypes.byref(r))
    wr = W.RECT()
    u32.GetWindowRect(hwnd, ctypes.byref(wr))
    ox, oy = client_to_screen(hwnd, 0, 0)
    ox, oy = ox - wr.left, oy - wr.top
    ww, wh = wr.right - wr.left, wr.bottom - wr.top
    sdc = u32.GetDC(None)
    mdc = g32.CreateCompatibleDC(sdc)
    bmp = g32.CreateCompatibleBitmap(sdc, ww, wh)
    old = g32.SelectObject(mdc, bmp)
    ok = u32.PrintWindow(hwnd, mdc, 2)  # PW_RENDERFULLCONTENT
    buf = (ctypes.c_ubyte * (ww * wh * 4))()

    class BMI(ctypes.Structure):
        _fields_ = [("biSize", W.DWORD), ("biWidth", W.LONG), ("biHeight", W.LONG), ("biPlanes", W.WORD), ("biBitCount", W.WORD),
                    ("biCompression", W.DWORD), ("biSizeImage", W.DWORD), ("a", W.LONG), ("b", W.LONG), ("c", W.DWORD), ("d", W.DWORD)]
    bmi = BMI(ctypes.sizeof(BMI), ww, -wh, 1, 32, 0, 0, 0, 0, 0, 0)
    g32.SelectObject(mdc, old)
    g32.GetDIBits.argtypes = [W.HDC, W.HBITMAP, W.UINT, W.UINT, ctypes.c_void_p, ctypes.c_void_p, W.UINT]
    g32.GetDIBits(mdc, bmp, 0, wh, buf, ctypes.byref(bmi), 0)
    g32.DeleteObject(bmp)
    g32.DeleteDC(mdc)
    u32.ReleaseDC(None, sdc)

    def get(x, y):
        o = ((y + oy) * ww + (x + ox)) * 4
        return (buf[o + 2] << 16) | (buf[o + 1] << 8) | buf[o]
    return (r.right, r.bottom, get) if ok else (0, 0, None)


class Proc:
    """A test program whose stdout lines are collected on a thread."""
    def __init__(self, exe, cwd=None):
        self.p = subprocess.Popen([exe], cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        self.lines = []
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for raw in self.p.stdout:
            self.lines.append(raw.decode("utf-8", "replace").rstrip())

    def wait_line(self, prefix, timeout=10.0):
        end = time.time() + timeout
        while time.time() < end:
            for l in self.lines:
                if l.startswith(prefix):
                    return l
            time.sleep(0.02)
        return None

    def finish(self, timeout=15):
        try:
            self.p.wait(timeout)
        except subprocess.TimeoutExpired:
            self.p.kill()
        time.sleep(0.1)
        return self.p.returncode, list(self.lines)
