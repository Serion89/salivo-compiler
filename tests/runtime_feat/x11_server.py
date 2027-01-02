"""Small X server for x11_wait.sal: python3 x11_server.py PROGRAM. Exits with the code of the program.

It answers what salivo_gfx_x11.inc asks and sends input in the same piece as an answer, where a client that handles its
buffer only once leaves it until something else arrives:
1. the window is shown: its state has changed
2. first answer about the state, with another change of the state: the client has to ask again
3. second answer, with key 1 and a change of the keyboard
4. answer about the keyboard, with key 2 and another change of the keyboard
5. second answer about the keyboard, with key 3
"""
import os
import socket
import struct
import subprocess
import sys

STATE, KEYS = 20, 101                   # GetProperty, GetKeyboardMapping
listener = socket.socket(socket.AF_UNIX)
for number in range(70, 100):
    try:
        listener.bind("\0/tmp/.X11-unix/X%d" % number)
        break
    except OSError:
        pass
listener.listen(1)
listener.settimeout(20)
env = dict(os.environ, DISPLAY=":%d" % number)
env.pop("WAYLAND_DISPLAY", None)
child = subprocess.Popen([sys.argv[1]], env=env)
link, _ = listener.accept()
link.settimeout(30)
data = b""


def take(n):
    global data
    while len(data) < n:
        more = link.recv(65536)
        if not more:
            raise EOFError
        data += more
    out, data = data[:n], data[n:]
    return out


def answer(fixed=b"", extra=b"", second=0):
    return struct.pack("<BBHI", 1, second, seq & 65535, len(extra) // 4) + fixed.ljust(24, b"\0") + extra


def key(code):
    return struct.pack("<BBHIIIIhhhhHBB", 2, code, seq & 65535, 1000 + code, 0x20, window, 0, 1, 1, 1, 1, 0, 1, 0)


def state_changed():
    return struct.pack("<BBHIIIB15x", 28, 0, seq & 65535, window, atoms["_NET_WM_STATE"], 999, 0)


def keyboard_changed():
    return struct.pack("<BBHBBB25x", 34, 0, seq & 65535, 1, 8, 248)


seq = window = states = maps = 0
atoms = {}
try:
    head = take(12)
    name, cookie = struct.unpack_from("<HH", head, 6)
    take((name + 3 & ~3) + (cookie + 3 & ~3))
    visual = struct.pack("<IBBHIIII", 0x21, 4, 8, 256, 0xFF0000, 0xFF00, 0xFF, 0)
    screen = struct.pack("<IIIIIHHHHHHIBBBB", 0x20, 0x22, 0xFFFFFF, 0, 0, 1000, 800, 300, 200, 1, 1, 0x21, 0, 0, 24, 1)
    body = struct.pack("<IIIIHHBBBBBBBBI", 1, 0x400000, 0x1FFFFF, 256, 4, 65535, 1, 1, 0, 0, 32, 32, 8, 255, 0) + b"test"
    body += struct.pack("<BBB5x", 24, 32, 32) + screen + struct.pack("<BBHI", 24, 0, 1, 0) + visual
    link.sendall(struct.pack("<BBHHH", 1, 0, 11, 0, len(body) // 4) + body)
    while True:
        request = take(4)
        op, _, words = struct.unpack("<BBH", request)
        request += take(words * 4 - 4)
        seq += 1
        if op == 1:                     # CreateWindow
            window = struct.unpack_from("<I", request, 4)[0]
        elif op == 8:                   # MapWindow
            link.sendall(state_changed())
        elif op == 16:                  # InternAtom
            size = struct.unpack_from("<H", request, 4)[0]
            atoms[request[8:8 + size].decode()] = 100 + len(atoms)
            link.sendall(answer(struct.pack("<I", 99 + len(atoms))))
        elif op == 43:                  # GetInputFocus
            link.sendall(answer())
        elif op == 98:                  # QueryExtension: none
            link.sendall(answer())
        elif op == STATE:
            if struct.unpack_from("<I", request, 8)[0] != atoms["_NET_WM_STATE"]:
                link.sendall(answer())  # the resources of the desktop: none
                continue
            states += 1
            extra = state_changed() if states == 1 else key(38) + keyboard_changed() if states == 2 else b""
            link.sendall(answer(struct.pack("<III", 4, 0, 0), b"", 32) + extra)
        elif op == KEYS:
            maps += 1                   # the first one belongs to the start of the program
            extra = key(39) + keyboard_changed() if maps == 2 else key(40) if maps == 3 else b""
            link.sendall(answer(b"", struct.pack("<I", 0x61) * request[5], 1) + extra)
except (EOFError, ConnectionError, socket.timeout):
    pass
try:
    sys.exit(child.wait(15))
except subprocess.TimeoutExpired:
    child.kill()
    print("the program hangs")
    sys.exit(1)
