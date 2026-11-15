# SPDX-License-Identifier: FSL-1.1-Apache-2.0
"""Generates the Stage 38.3 test and example assets (deterministic; re-run to rebuild them).

  tests/stage38_3/assets/   sheet.png, colors.jpg, colors.gif, corrupt.png, beep.wav, blip.wav,
                            corrupt.wav, bad.ttf
  examples/game/assets/     hero.png, tiles.png, coin.png, jump.wav, coin.wav, music.wav

PNG and WAV are written with the standard library; JPEG and GIF go through .NET System.Drawing
(Windows PowerShell), the only encoders at hand without a dependency.
Usage: python scripts/gen_engine_assets.py
"""
import math, os, struct, subprocess, wave, zlib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TESTS = os.path.join(ROOT, "tests", "stage38_3", "assets")
EXAMPLES = os.path.join(ROOT, "examples", "game", "assets")


def png(path, w, h, px):
    """px(x, y) -> (r, g, b, a)"""
    raw = b"".join(b"\0" + bytes(c for x in range(w) for c in px(x, y)) for y in range(h))
    chunk = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    data = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")
    open(path, "wb").write(data)


def wav(path, ms, tone, rate=22050):
    """tone(t seconds) -> sample -1..1, 16-bit mono"""
    n = rate * ms // 1000
    with wave.open(path, "wb") as f:
        f.setnchannels(1)
        f.setsampwidth(2)
        f.setframerate(rate)
        f.writeframes(b"".join(struct.pack("<h", int(max(-1, min(1, tone(i / rate))) * 20000)) for i in range(n)))


def dotnet_image(path, fmt):
    """32 x 16: left half pure red, right half pure blue (JPEG / GIF through System.Drawing)."""
    ps = ("Add-Type -AssemblyName System.Drawing;"
          "$b = New-Object System.Drawing.Bitmap 32,16;"
          "for ($x = 0; $x -lt 32; $x++) { for ($y = 0; $y -lt 16; $y++) {"
          " if ($x -lt 16) { $b.SetPixel($x, $y, [System.Drawing.Color]::FromArgb(255, 255, 0, 0)) }"
          " else { $b.SetPixel($x, $y, [System.Drawing.Color]::FromArgb(255, 0, 0, 255)) } } };"
          f"$b.Save('{path}', [System.Drawing.Imaging.ImageFormat]::{fmt}); $b.Dispose()")
    subprocess.run(["powershell", "-NoProfile", "-Command", ps], check=True)


def square(t, f):
    return 1.0 if math.sin(2 * math.pi * f * t) >= 0 else -1.0


def tests():
    os.makedirs(TESTS, exist_ok=True)
    # 4 cells of 16 x 16: red, green, blue, and red-left / green-right (mirroring check)
    cells = [(255, 0, 0, 255), (0, 255, 0, 255), (0, 0, 255, 255)]
    png(os.path.join(TESTS, "sheet.png"), 64, 16,
        lambda x, y: cells[x // 16] if x < 48 else ((255, 0, 0, 255) if x < 56 else (0, 255, 0, 255)))
    dotnet_image(os.path.join(TESTS, "colors.jpg"), "Jpeg")
    dotnet_image(os.path.join(TESTS, "colors.gif"), "Gif")
    open(os.path.join(TESTS, "corrupt.png"), "wb").write(b"\x89PNG\r\n\x1a\n" + b"not really a png" * 4)
    wav(os.path.join(TESTS, "beep.wav"), 1000, lambda t: 0.5 * math.sin(2 * math.pi * 440 * t))
    wav(os.path.join(TESTS, "blip.wav"), 200, lambda t: 0.5 * math.sin(2 * math.pi * 880 * t))
    open(os.path.join(TESTS, "corrupt.wav"), "wb").write(b"RIFF\x24\x00\x00\x00WAVEjunk" + b"\x00" * 32)
    open(os.path.join(TESTS, "bad.ttf"), "wb").write(b"\x00\x01\x00\x00" + b"not a font" * 8)


def examples():
    os.makedirs(EXAMPLES, exist_ok=True)
    clear = (0, 0, 0, 0)
    skin, shirt, pants, eye = (255, 205, 160, 255), (220, 60, 60, 255), (50, 70, 160, 255), (20, 20, 20, 255)

    def hero(x, y):
        # 6 frames of 24 x 32: 0 idle, 1-4 run, 5 jump
        f, x = x // 24, x % 24
        leg = [0, 3, 0, -3, 0, 4][f]
        if 6 <= x < 18 and 2 <= y < 12:
            return eye if (y == 6 and x in (13, 15)) else skin
        if 5 <= x < 19 and 12 <= y < 22:
            return shirt
        if 22 <= y < 32:
            if 6 <= x - max(leg, 0) < 10 or 14 <= x + max(-leg, 0) < 18:
                return pants
        return clear
    png(os.path.join(EXAMPLES, "hero.png"), 144, 32, hero)

    def tiles(x, y):
        # 3 tiles of 32 x 32: grass ground, brick, stone
        t, x = x // 32, x % 32
        if t == 0:
            return (90, 190, 70, 255) if y < 8 else ((140, 95, 55, 255) if (x + y) % 9 else (120, 80, 45, 255))
        if t == 1:
            mortar = y % 8 == 0 or (x + (16 if (y // 8) % 2 else 0)) % 32 == 0
            return (200, 190, 170, 255) if mortar else (170, 70, 50, 255)
        return (120, 125, 135, 255) if (x * 7 + y * 3) % 11 else (100, 104, 112, 255)
    png(os.path.join(EXAMPLES, "tiles.png"), 96, 32, tiles)

    def coin(x, y):
        # 4 frames of 16 x 16: a spinning coin (ellipse narrowing)
        f, x = x // 16, x % 16
        rx = [7, 5, 2, 5][f]
        dx, dy = x - 7.5, y - 7.5
        if rx and (dx / (rx + 0.5)) ** 2 + (dy / 7.5) ** 2 <= 1:
            return (255, 215, 0, 255) if abs(dx) < rx - 1 else (200, 150, 0, 255)
        return clear
    png(os.path.join(EXAMPLES, "coin.png"), 64, 16, coin)

    wav(os.path.join(EXAMPLES, "jump.wav"), 180, lambda t: 0.4 * square(t, 300 + 1800 * t))
    wav(os.path.join(EXAMPLES, "coin.wav"), 160, lambda t: 0.4 * square(t, 990 if t < 0.06 else 1320))
    notes = [262, 330, 392, 523, 392, 330, 294, 349, 440, 349, 294, 247]  # 12 eighth notes, 3 s loop
    wav(os.path.join(EXAMPLES, "music.wav"), 3000,
        lambda t: 0.15 * square(t, notes[int(t / 0.25) % 12]) * (1 - (t % 0.25) * 2))


if __name__ == "__main__":
    tests()
    examples()
    print("assets written")
