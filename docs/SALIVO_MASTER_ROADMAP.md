# Salivo Master Architectural Roadmap (Stages 36–38+)

> **Authoritative Ecosystem Specification & Track Execution Plan**
> **Current Platform Status**: Stage 35.4 Self-Hosting Bootstrap Stage 3 Freeze Complete (Fixed-Point Convergence Verified $\text{SHA256}(C_2) \equiv \text{SHA256}(C_3)$).

---

## 🏛️ Executive Track Architecture Overview

The Salivo platform roadmap is structured into 5 foundational engineering tracks spanning core compiler self-hosting, high-concurrency web microservices, WebAssembly frontend platforms, and native GUI/Game engines:

```
+-----------------------------------------------------------------------------------+
|                            SALIVO PLATFORM ARCHITECTURE                           |
+-----------------------------------------------------------------------------------+
|  Track 1: Self-Hosting Compiler Core (Stage 35.1 - 35.4 FREEZE PASSED)            |
|  Track 2: Standard Library & ARC Memory Runtime (Complete)                        |
|  Track 3: High-Performance Web & Backend Platform (STAGE 36)                     |
|  Track 4: WebAssembly & Browser Frontend Platform (STAGE 37)                      |
|  Track 5: Native GUI & 2D/3D Game Platform (STAGE 38)                              |
+-----------------------------------------------------------------------------------+
```

---

## ⚡ TRACK 3: HIGH-PERFORMANCE WEB & BACKEND PLATFORM (STAGE 36)

```
       +---------------------------------------------------------------------+
       | STAGE 36.1: Multi-Threaded Async I/O Runtime (IOCP/Epoll/Kqueue)   |
       +---------------------------------------------------------------------+
                                          |
                                          v
       +---------------------------------------------------------------------+
       | STAGE 36.2: Zero-Copy HTTP/1.1 & HTTP/2 Streaming Engine           |
       +---------------------------------------------------------------------+
                                          |
                                          v
       +---------------------------------------------------------------------+
       | STAGE 36.3: Production Web Framework (@salivo/web & JWT/CORS)       |
       +---------------------------------------------------------------------+
                                          |
                                          v
       +---------------------------------------------------------------------+
       | STAGE 36.4: Unified DB Connection Pooling (PostgreSQL/MySQL/SQLite) |
       +---------------------------------------------------------------------+
```

### Stage 36.1: Multi-Threaded Async I/O Runtime
- **Platform Drivers**: Native OS event loops via **IOCP** (Windows), **Epoll** (Linux), and **Kqueue** (macOS).
- **Core Capabilities**: Non-blocking M:N cooperative task scheduler integrated with `salivo.std.sync` channels.
- **I/O Polling**: Non-blocking TCP/UDP socket event notifications with zero OS thread allocation per socket.

### Stage 36.2: Zero-Copy HTTP/1.1 & HTTP/2 Streaming Engine (`@salivo/http`)
- **Protocol Parser**: Zero-allocation HTTP header parser and chunked transfer encoding stream reader.
- **Wire Optimization**: HTTP/2 multiplexed streams, HPACK header compression, and zero-copy buffer transfers.

### Stage 36.3: Production Web Server Framework (`@salivo/web`)
- **Router Engine**: Radix-tree parameter route dispatcher (`/api/v1/users/:id`).
- **Security & Auth**: Built-in middleware for CORS header policy, rate limiting, and JWT auth verification.
- **Response Formatter**: Automatic JSON object serialization and streaming response support.

### Stage 36.4: Unified Database Connection Pooling (`@salivo/db` & `@salivo/sqlite`)
- **Drivers**: Connection poolers for PostgreSQL, MySQL, and embedded SQLite3 (`@salivo/sqlite`).
- **Thread Safety**: Concurrent connection checkout, health checking, and automatic transaction rollback on scope drop.

---

## 🌐 TRACK 4: WEBASSEMBLY & BROWSER FRONTEND PLATFORM (STAGE 37)

### Stage 37.1: WebAssembly Target Backend
- **Target Triple**: `wasm32-unknown-unknown` native code generation via LLVM backend (`compiler/backend/llvm_backend.sal`).
- **Memory Model**: Linear memory page allocation, WASM memory exports, and ARC reference counting inside WASM linear memory.

### Stage 37.2: Browser DOM & JavaScript FFI
- **DOM Bindings**: Direct element selection, attribute manipulation, and event listener registration (`document`, `window`, `fetch`).
- **JS Interop**: Typed FFI over opaque, generation-checked handles (`jsGetStr`, `jsSetInt`, `jsCall`, ...). No `eval`, by design.
- **Implemented**: `salivo.std.browser`, host bridge `scripts/salivo_browser.mjs` — see `docs/STAGE_37_2_BROWSER.md`; status in `STAGE_37_2_VERIFICATION_REPORT.json`.

### Stage 37.3: Reactive Frontend UI Framework (`@salivo/ui`)
- **Architecture**: Fine-grained reactive signals with direct DOM bindings (no virtual DOM).
- **Component Tree**: Components with an ownership tree; templates (`<div on:click={f}>{signal}</div>`) lowered by both front ends.
- **Implemented**: `salivo.std.ui` — see `docs/STAGE_37_3_UI.md`; status in `STAGE_37_3_VERIFICATION_REPORT.json`.

---

## 🎮 TRACK 5: NATIVE GUI & 2D/3D GAME PLATFORM (STAGE 38)

### Stage 38.1: Native Desktop Windowing & Canvas (`salivo.std.desktop`) — implemented (Windows)
- **Implemented**: Win32 windows with one OpenGL context each, one event loop (close, resize, move, focus, keys, text, mouse, wheel), generation handles, enforced platform thread, borderless fullscreen, DPI scale, GPU canvas with read-back. See docs/STAGE_38_1_DESKTOP.md and STAGE_38_1_VERIFICATION_REPORT.json.
- **Future**: Cocoa (macOS) and Wayland / X11 (Linux) backends, text rendering, layout widgets.

### Stage 38.2: 2D/3D Game Engine Bindings (`salivo.std.game`) — implemented (Windows, OpenGL)
- **Implemented**: game loop with delta and fixed timestep, frame-accurate input, sprites, 2D camera, textures and BMP assets, meshes, perspective camera, depth, GLSL shaders, generation-checked scene entities. See docs/STAGE_38_2_GAME.md and STAGE_38_2_VERIFICATION_REPORT.json.
- **Future**: Vulkan / Direct3D 12 / Metal backends, ECS, audio, physics, asset pipeline.

---

## 🚀 Stage 3 Compiler Optimization Pipeline Target (Stage 36.4 Integration)

In parallel with Stage 36 backend expansion, the 10 high-level optimization passes (`constant_folding`, `copy_propagation`, `cse`, `dce`, `gvn`, `licm`, `sccp`) will be integrated directly into `compiler/stage3/optimizer/` to maximize native binary throughput:

| Optimization Goal | Pass Name | Impact |
| :--- | :--- | :--- |
| **Dead Code Elimination** | `dce.sal` | Removes unused basic blocks & unreferenced SSA variables |
| **Constant Folding** | `constant_folding.sal` | Calculates static expressions at compile time |
| **Loop-Invariant Motion** | `licm.sal` | Hoists invariant calculations outside loops |
| **Copy Propagation** | `copy_propagation.sal` | Eliminates redundant SSA assignments |

---

## 📈 Summary Milestone Roadmap Matrix

| Stage | Milestone Name | Primary Deliverables | Status |
| :---: | :--- | :--- | :---: |
| **35.4** | **Stage 3 Bootstrap Freeze** | Fixed-point $C_2 \equiv C_3$ convergence, 16/16 freeze gates | ✅ **PASSED** |
| **36.1** | **Async I/O Runtime** | IOCP (Win) / Epoll (Linux) / Kqueue (macOS) M:N event loops | 🎯 **ACTIVE** |
| **36.2** | **Zero-Copy HTTP Engine** | `@salivo/http` HTTP/1.1 & HTTP/2 streaming parser | ⏳ Next |
| **36.3** | **Production Web Server** | `@salivo/web` Radix Router, JWT, CORS, middleware | ⏳ Next |
| **36.4** | **Database Pooling & Optimizer** | PostgreSQL/MySQL/SQLite pools & `stage3/optimizer/` | ⏳ Next |
| **37.1** | **WASM Target Backend** | `wasm32-unknown-unknown` LLVM codegen | ⏳ Future |
| **37.2** | **DOM & JS FFI** | Browser DOM bindings (`document`, `window`, `fetch`) | Implemented (see STAGE_37_2_VERIFICATION_REPORT.json) |
| **37.3** | **Reactive UI Framework** | `@salivo/ui` signals and component tree | Implemented (see STAGE_37_3_VERIFICATION_REPORT.json) |
| **38.1** | **Native Windowing & Canvas** | `salivo.std.desktop` Win32 + OpenGL (Cocoa / Wayland future) | ✅ Implemented (Windows) |
| **38.2** | **2D/3D Game Engine** | `salivo.std.game` on OpenGL (Vulkan / D3D12 future) | ✅ Implemented (Windows) |
