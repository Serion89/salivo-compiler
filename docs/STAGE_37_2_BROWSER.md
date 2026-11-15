# Stage 37.2 — Browser DOM and JavaScript FFI

A Salivo program compiled for `wasm32` can use the browser: the document, elements, attributes,
text, events, timers, `fetch`, and typed access to JavaScript properties. The API is the standard
module `salivo.std.browser`.

```
sf build app.sal --target wasm32                       # build/app.wasm
node scripts/browser_e2e.mjs --serve build              # open http://127.0.0.1:PORT/?m=app
```

In a page of your own, load the module with the host bridge:

```js
import { startSalivo } from "./salivo_browser.mjs";     // scripts/salivo_browser.mjs
const app = await startSalivo(await (await fetch("app.wasm")).arrayBuffer());
```

Verification: `python scripts/stage37_2_37_3.py` writes `STAGE_37_2_VERIFICATION_REPORT.json`.

## Architecture

```
Salivo source ── sf front end ── Stage 3 compiler ── wasm32 backend (Stage 37.1)
      │                                                  │
salivo.std.browser (std/browser.sal)               links salivo_wasm_runtime.c
      │ rtbr* intrinsics                           + salivo_browser_runtime.c (only when used)
      ▼                                                  │
salivo_browser_runtime.c ── imports "browser.*" ─▶ scripts/salivo_browser.mjs ─▶ DOM, timers, fetch
                         ◀─ export salivo_br_invoke ── (callbacks)
```

- The `rtbr*` intrinsics are declared once, in `crates/salivo_backend/src/salivo_browser_abi.def`.
  The host front end (`crates/salivo_common/src/aio_abi.rs`) and Stage 3
  (`compiler/stage3/semantic.sal`) read that file, as they do for `rtaio*` and `rtdb*`.
- There is no second compiler path and no second runtime. Stage 3 emits the module with the 37.1
  backend; `compileWasmModule` adds `salivo_browser_runtime.c` to the link only when the IR
  declares a `salivo_br_*` symbol.
- A program that uses no browser API has exactly the 37.1 imports (`salivo.write`, `salivo.exit`)
  and exports (`_start`, `memory`), and still runs under `scripts/wasm_host.mjs`.
- A module that uses the browser API fails to instantiate under the Node host (`module="browser"`
  missing); Node is not a browser.
- On a native target, `sf build` / `sf run` refuse a file that imports `salivo.std.browser` or
  `salivo.std.ui` or calls an `rtbr*` intrinsic: *"uses salivo.std.browser, which is only
  available in the browser: build it with --target wasm32"*. With either compiler, nothing falls
  back: the symbols exist only in the wasm runtime, so a native link would fail.

## Host ABI

Imports from module `browser` (all `i32` unless noted; strings are UTF-8 `(pointer, byte length)`):

| Import | Purpose |
| --- | --- |
| `window()`, `document()` | Permanent handles to `window` and `document`. |
| `release(h)` | Ends a handle (a value, listener, timer or fetch). |
| `stat(kind)` | Live handles / listeners / timers / fetches, callbacks dispatched, linear memory bytes. |
| `same(a, b)` | 1 when both handles name the same JS value. |
| `error()`, `take(dst)` | Last error message; copy a staged string into linear memory. |
| `query`, `byid`, `create`, `createtext` | `querySelector`, `getElementById`, `createElement`, `createTextNode`. |
| `insert`, `remove`, `parent`, `childcount`, `child` | Tree mutation and navigation. |
| `settext`, `text`, `setattr`, `attr`, `hasattr`, `removeattr`, `tag` | Text and attributes. |
| `typeof`, `getstr`, `setstr`, `getint`, `setint` (`i64`), `getbool`, `setbool`, `getobj`, `call`, `callstr` | Typed property access and method calls. |
| `listen(h, type, fn, ctx: i64)`, `timer(ms, repeat, fn, ctx: i64)`, `fetch(method, url, headers, body, fn, ctx: i64)` | Callback registrations. |

Export added by the bridge: `salivo_br_invoke(fn: i32, ctx: i64, event: i32) -> i64`, the single
entry point for every callback. `_start` and `memory` are unchanged.

The intrinsic table (`salivo_browser_abi.def`) records, for every function, its C symbol,
signature, blocking behaviour, thread rules and ownership; `@abi_version 37201`.

## Values and handles

JavaScript values never enter linear memory. The host keeps a handle table; a handle is
`generation << 20 | index` (a positive `i32`).

- Handle 0 is null (`querySelector` with no match, a `null` property).
- A released slot is reused with the next generation, so a stale handle never names a newer
  object. A slot whose generation reaches 2047 is retired, never reused.
- The table holds at most 2^20 − 1 live handles; beyond that calls return −11.
- `window` and `document` are permanent: releasing them is −7.

Salivo `int` values that do not fit a slot (≤ 0, > 2^31 − 1) are rejected in the wasm runtime
before they reach the host.

### Ownership

| Object | Owner | Ends when |
| --- | --- | --- |
| Element / node / object handle | the Salivo caller | `jsRelease`; the DOM node itself stays wherever it is in the document |
| Listener | the caller (handle from `addEvent`) | `removeEvent` / `jsRelease`, or the program ends |
| Timer | the caller | `timerCancel`; a one-shot timer also ends right after its callback |
| Fetch | the caller | `fetchCancel` (aborts it: the callback never runs) or completion (after the callback) |
| Event / response in a callback | the host (borrowed: `jsRelease` on it is −7) | when the callback returns |
| `window`, `document` | the host | never |

Releasing any handle twice is −10, never a crash. The DOM tree itself is browser-owned: Salivo
handles are references, and detaching (`domRemove`) does not invalidate them.

## Strings

- Salivo → JS: the bytes of the NUL-terminated string are decoded as UTF-8 with a fatal decoder.
  Invalid UTF-8 is rejected with −21; nothing is replaced or truncated.
- JS → Salivo: encoded as UTF-8 into a new compiler-owned string. A JS string containing NUL is
  rejected with −21 (a Salivo string cannot hold NUL; truncating it would change the value).
- Byte length is not character count: `"héllo 世界 🎉 ñ"` is 21 bytes.
- Text set with `domSetText` / `domCreateText` is never parsed as HTML. There is no raw-HTML API.

## Numbers

- `jsGetInt` accepts a JS number only if it is a safe integer (|v| ≤ 2^53 − 1) or a boolean;
  `NaN`, `Infinity`, `1.5` and `2^60` are −21. `-0` reads as 0.
- `jsSetInt` rejects values outside ±(2^53 − 1) with −21 instead of rounding them. BigInt is not
  used.
- Floating-point properties are not part of this stage.

## Errors

Every intrinsic runs inside a guard. A JavaScript exception becomes −20 with its
`"Name: message"` kept for `browserError()` (for example `RangeError: boom`, `SyntaxError: ...` for
an invalid selector). Nothing is turned into a fake success.

| Code | Meaning |
| --- | --- |
| −7 | invalid argument (null callback, negative delay, malformed header line, permanent or borrowed handle) |
| −10 | invalid, released or stale handle |
| −11 | handle table full |
| −20 | JavaScript / DOM exception |
| −21 | type or conversion error |

Functions that return a string set `browserStatus()` (0 = ok) and return `""` on failure.

## Events, timers and fetch

A callback is a Salivo `func(int) -> int` value plus an `int` context:

```salivo
func onClick(ctx: int) -> int {
    let ev = currentEvent();              // borrowed for this call
    jsCall(ev, "preventDefault");
    return 0;
}
addEvent(button, "click", onClick, 42);   // onClick(42) per click
```

- The browser event loop schedules everything; the module never blocks or sleeps.
- Before every call the host checks the registration is still live, so a removed listener, a
  cancelled timer or an aborted fetch never calls back.
- Reentrancy: a callback may cause another event synchronously (`jsCall(el, "click")`); the nested
  callback runs to completion first and `currentEvent()` is restored afterwards. A listener may
  remove itself or a later listener on the same event; the removed one is not called (DOM rules).
- `fetchStart` resolves once with a response object: `fetchStatus`, `fetchBody`, `fetchHeader`,
  and `fetchError`, which is `""`, `"http"` (status ≥ 400), `"network"` (no response, status 0) or
  `"invalid"` (body unreadable). An aborted request never calls back.
- A panic (or any trap) inside a callback ends the program: the host records the status, removes
  every listener and timer and aborts every fetch, so nothing calls the stopped module.
- Threads: browser wasm here is single-threaded; there are no workers.

## Supported and unsupported

Supported: document/window, `querySelector`, `getElementById`, element and text creation,
insert/append/move/remove, parent and children, text, attributes (any name, including `aria-*`,
`role`, `data-*`), typed property get/set for string/int/bool/object, method calls with zero or
one string argument, events (any type name), timers, fetch with method, headers and body.

Not supported in this stage: `querySelectorAll`, float properties, methods with other argument
lists, raw HTML, `eval`/`Function` (deliberately absent), workers, WebSocket, storage APIs,
streaming bodies, request cancellation reported as a result (cancel suppresses the callback).

## Known limitations

- A one-shot timer's handle is live during its own callback; `browserStat(2)` counts it.
- Strings returned to Salivo are freed by the compiler when they are temporaries (see Stage 3
  string ownership: since 37.2 a function that always returns a fresh string hands ownership to
  its caller). A string stored in a global or a struct field is kept, as before.

## Tests

`tests/stage37_2/` — `dom`, `events`, `timers`, `fetch`, `trap`, run in headless Chrome by
`scripts/browser_e2e.mjs` with `tests/stage37_2/scenarios.mjs`: trusted mouse and keyboard input
through the DevTools protocol, and a local HTTP fixture server for fetch. Each program is built and
run at `-O0` to `-O3`.
