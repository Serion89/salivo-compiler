# Stage 38.1: Native Desktop Windowing and Canvas

`salivo.std.desktop` opens real native windows, runs the native event loop, delivers keyboard,
mouse and window events, and draws through a real OpenGL context. Programs are compiled to native
code by the Stage 3 compiler (`sf build` / `sf run`). The browser, the DOM, JavaScript and
WebAssembly are not involved.

Verification: `python scripts/stage38_1_38_2.py` writes `STAGE_38_1_VERIFICATION_REPORT.json` and
`STAGE_38_1_MANIFEST.json`.

## Platform scope

| Platform | Status |
| :--- | :--- |
| Windows x86-64 (`x86_64-pc-windows-msvc`), Win32 + WGL/OpenGL | Supported and verified (real desktop E2E) |
| Linux with a desktop (`DISPLAY` is set) | 2D windows over the X11 protocol, also on Wayland through XWayland (`salivo_gfx_x11.inc`; no library needed). One window, no 3D or sound, no dead keys or input methods. Checked with Xvfb and openbox in Docker, x86-64. |
| Linux without a desktop (Salivo OS) | The process takes the whole screen (KMS or fbdev) and the input devices. |
| macOS | Unsupported. Every call returns -12 and strings are empty. The code compiles there. |
| `wasm32` | Not available. The desktop runtime is native-only, so a wasm32 build that uses it fails to link. Use `salivo.std.browser` / `salivo.std.ui` in the browser. |

## Architecture

```
std/desktop.sal (public API, PascalCase constants, camelCase functions)
        |  rtsys* intrinsics (crates/salivo_backend/src/salivo_sys_abi.def, ABI 38100)
crates/salivo_backend/src/salivo_gfx_runtime.inc  (included by salivo_sys_runtime.c)
        |  Win32 (user32, gdi32) + OpenGL 1.1 (opengl32) + OpenGL 1.5/2.0 entry points via wglGetProcAddress
Windows / GPU driver
```

The runtime is part of the Stage 38 system runtime object, which every Stage 3 executable links
(unused functions are removed by the linker). No compiler change was needed: the Stage 3 compiler
reads the ABI rows from `salivo_sys_abi.def`. Stage 38.2 (`salivo.std.game`) uses the same windows,
event queue and contexts; there is one window system.

External dependencies: none new. `opengl32`, `user32` and `gdi32` are Windows system libraries,
named in the runtime with `#pragma comment(lib, ...)`. OpenGL 1.5 (buffers) and 2.0 (GLSL) entry
points are loaded at run time; when a driver lacks them, the functions that need them return -12.

## Ownership and lifetime

- A window is an `int` generation handle: `(generation << 16) | (slot + 1)`. The program owns it
  from `windowCreate` until `windowDestroy`. Native handles (HWND, HDC, HGLRC) never reach Salivo.
- `windowDestroy` releases, in order: every texture, mesh and shader created for the window (they
  need its context), the window's queued events, the OpenGL context, the device context, the OS
  window. A second `windowDestroy` returns -10 and does nothing.
- Destroying a window bumps its slot generation. Old handles stay invalid forever (-10), even when
  the slot is reused by a new window.
- The OS close button and Alt+F4 only queue `EventClose`. Nothing is destroyed until the program
  calls `windowDestroy`.

## Window state machine

| State | Entered by | Allowed |
| :--- | :--- | :--- |
| Hidden | `windowCreate`, `windowHide` | every call; `windowFocus` returns -15 |
| Shown | `windowShow`, `windowRestore` | every call |
| Minimized | `windowMinimize` or the user | every call; frames still render at the last size |
| Fullscreen (flag) | `windowFullscreen(win, true)` | `windowResize` / `windowMove` return -15 |
| Destroyed | `windowDestroy` | nothing: every call returns -10 |

Frame state: `frameBegin` opens a frame (a second `frameBegin` returns -15); `frameClear`,
`fillRect`, `framePixel` and all Stage 38.2 draw calls need an open frame (-15 otherwise);
`present` closes it.

## Threading and the event loop

The first thread that creates a window owns all windows, the event queue and every drawing call
for the life of the process. Calls from another thread return -13 (enforced, not documented
convention). There is one event loop: `eventPoll` (non-blocking) or `eventWait(ms)` (sleeps
without spinning) process OS messages and return the next queued event.

Re-entrancy: the window procedure never calls into Salivo. It only appends to a bounded queue
(1024 events; consecutive mouse moves are merged; overflow drops new ordinary events and counts
them in `desktopStat(5)`). A close, focus change, key-up or button-up is never dropped for ordinary
traffic: on a full queue it evicts the oldest ordinary event instead (a close evicts any non-close
event). `keyDown` and `mouseDown` read state kept apart from the queue, so they are exact even
after drops. `mouseDown` is false for a button outside 1..3. Every event and input accessor
(`eventKey`, `keyDown`, `mouseX`, `desktopStat`, ...) returns -13 off the owning thread. Events are handled after `eventPoll` returns, so a handler can resize or destroy
windows freely; destroying a window removes its queued events, so no event can reach a destroyed
window. While the user drags a window border, Windows runs a modal loop and the program's frames
pause until the drag ends (events are queued and delivered afterwards).

## Events

| Constant | Fields |
| :--- | :--- |
| `EventClose` | close request |
| `EventResize` | `eventWidth`, `eventHeight`, `eventState` (0 normal, 1 minimized, 2 maximized) |
| `EventMove` | `eventX`, `eventY` (outer top-left, screen pixels) |
| `EventFocus` | `eventFocused` |
| `EventKeyDown` / `EventKeyUp` | `eventKey` (virtual key = logical key), `eventScancode` (physical key), `eventRepeat` |
| `EventText` | `eventChar` (Unicode code point, surrogate pairs combined) |
| `EventMouseMove` | `eventX`, `eventY` |
| `EventMouseDown` / `EventMouseUp` | `eventButton` (1 left, 2 right, 3 middle), `eventX`, `eventY` |
| `EventWheel` | `eventDelta` (120 per notch), `eventX`, `eventY` |

Key and text input are separate: `EventKeyDown` reports which key, `EventText` reports which
character it typed (dead keys and IME composition are delivered by Windows as finished characters;
there is no composition preview). Focus loss queues a key-up for every held key and a button-up for
every held button, so no key stays stuck. A lone Alt or F10 does not open the system menu (it
would stall the frame loop); Alt+F4 still closes.

## Coordinates, DPI and color

The process is per-monitor DPI aware. All sizes and coordinates are physical pixels: client area
origin top-left, y down. `windowScale` reports the DPI scale x1000 (1250 at 120 DPI). When the
window moves to a monitor with another DPI, Windows' suggested size is applied and an
`EventResize` follows. Colors are `0xRRGGBBAA` (`rgba(r, g, b, a)`).

## Canvas and presentation

`frameBegin` makes the window's context current, sets the viewport to the current client size and
a pixel projection (so a resize is picked up on the next frame), and enables alpha blending.
`present` swaps buffers. Vertical sync is on by default (`WGL_EXT_swap_control`); `windowVsync`
changes the real swap interval or returns -12 without the extension. There is no render thread.
`framePixel` reads the frame being drawn back from the GPU (verification and tests).

Fullscreen is borderless fullscreen on the window's monitor. The display mode is never changed,
so nothing needs restoring at exit. Exclusive fullscreen is not implemented.

## Errors

-7 invalid argument, -8 OS failure, -10 invalid or destroyed handle, -11 table full (4096 objects),
-12 unsupported platform or driver feature, -13 wrong thread, -14 resource of another window,
-15 invalid state, -16 asset not found, -17 invalid asset, -18 shader failure, -19 graphics failure
(no pixel format or context). `errorName(code)` gives the text. A failed `windowCreate` never
returns a handle.

## API

Windows: `windowCreate`, `windowDestroy`, `windowShow`, `windowHide`, `windowMinimize`,
`windowMaximize`, `windowRestore`, `windowFocus`, `windowTitle`, `windowResize`, `windowMove`,
`windowFullscreen`, `windowVsync`, `windowWidth`, `windowHeight`, `windowX`, `windowY`,
`windowShown`, `windowIsFullscreen`, `windowMinimized`, `windowFocused`, `windowScale`,
`windowAlive`. Events: `eventPoll`, `eventWait`, `eventWindow`, `eventKey`, `eventScancode`,
`eventRepeat`, `eventChar`, `eventButton`, `eventDelta`, `eventFocused`, `eventWidth`,
`eventHeight`, `eventState`, `eventX`, `eventY`. Input state: `keyDown`, `mouseX`, `mouseY`,
`mouseDown`. Canvas: `frameBegin`, `frameClear`, `fillRect`, `framePixel`, `present`, `rgba`.
Other: `timeMicros`, `desktopStat` (0 windows, 1 textures, 2 meshes, 3 shaders, 4 draw calls, 5 dropped
events, 6 queued events, 7 sounds), `graphicsInfo`, `errorName`.

## Tests and evidence

- `tests/stage38_1/desktop_core.sal`: lifecycle, state machine, resize/viewport, position,
  fullscreen, DPI, vsync, frame lifecycle, read-back pixels, destruction, stale and forged handles,
  multiple windows, thread affinity, 300 create/render/destroy cycles with heap measurement,
  performance sanity. Built and run at -O0..-O3 by the Stage 3 compiler (and once by the Rust
  pipeline).
- `tests/stage38_1/desktop_e2e.sal` with `scripts/desktop_e2e.py`: a shown window captured through
  the OS (`PrintWindow`, independent of the program's own read-back) and driven by real OS input
  (`SendInput` keys, Unicode text, mouse click, wheel, Alt+F4).
- `examples/desktop/*.sal`: each example is built, shown, captured and closed with a real
  `WM_CLOSE`.

Not covered: sanitizers (ASan/UBSan/TSan are not run on this runtime), Linux and macOS (no
backend), exclusive fullscreen, multi-monitor DPI transitions (implemented, not exercised by the
tests), IME composition UI.

## Light windows

`windowCreateLight(title, width, height)` opens a window that the processor draws into a bitmap, without OpenGL. Use it for
tools; use `windowCreate` for games. On Windows an empty test window used 4.2 MB of private memory instead of 60.5 MB
(one PC with an NVIDIA driver, 900 x 600). The bitmap needs width x height x 4 bytes.

- Works: rectangles, rounded boxes, circles, clipping, `framePixel`, textures, sprites, text in any language, icon fonts.
- Dragging an edge or corner does not stop the program: it gets an `EventResize` for every step and can draw each size.
  Windows cannot snap a window while an edge is dragged this way; moving by the title bar is unchanged.
- Returns -12: turned sprites, `camera2d`, `camera3d`, meshes, shaders, `windowVsync`.
