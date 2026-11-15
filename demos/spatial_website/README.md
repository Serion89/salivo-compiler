# Task Manager (Salivo)

A live Windows Task Manager written entirely in Salivo: a native server that reads the system
through `salivo.std.sys`, and a WebAssembly client that runs in the browser.

## Run

```
spm run dev
```

This builds `frontend/client.sal` to `build/client.wasm`, starts `backend/server.sal` on
http://127.0.0.1:9555 and opens the browser. Stop it with Ctrl+C.

Requirements: Windows, the Salivo toolchain (`sf`, `spm`) on PATH.

Environment variables:

| Variable | Default | Meaning |
| --- | --- | --- |
| `TM_PORT` | `9555` | Port to listen on (127.0.0.1 only) |
| `TM_NO_BROWSER` | unset | Set to any value to skip opening the browser |
| `TM_TZ_MINUTES` | `330` | Offset from UTC used for Activity times |

## Layout

```
backend/server.sal     sampling, history, activity log, HTTP server, view rendering
frontend/client.sal    page shell, view state, events, context menu, cube
frontend/style.css     theme
frontend/index.html    loads client.wasm
frontend/salivo_browser.mjs   Salivo browser host (toolchain file, not app code)
build/                 generated: client.wasm, program icons
```

## Pages

- Processes: grouped into Apps, Background processes and Windows processes, with icons, CPU,
  memory, threads and handles. Expand a group to see its processes.
- Performance: CPU (overall or per logical processor), memory with composition, disk, network
  and GPU, each with a 60-sample graph and hardware details.
- Activity: processes starting and exiting, CPU and memory spikes with the processes behind
  them, apps that stop responding, and processes whose memory keeps growing.
- App history, Startup apps, Users, Details, Services.

Right-click a process for End task, Go to details, Open file location, Search online and copy
actions. Delete ends the selected task; Ctrl+F or / focuses search. The update speed control
samples every 0.5 s (High), 1 s (Normal), 4 s (Low) or not at all (Paused).

## How it works

The server samples only when a page asks for a view and the update interval has passed, so it
costs nothing while no page is open. The Activity log records only while a page is open.

`GET /api/view` returns records that the client applies to the page:

```
<<<h id        set innerHTML
<<<t id        set textContent
<<<c id        set className
<<<a id name   set an attribute (empty value removes it)
<<<p ms        refresh again after ms
```

## Security

The server listens on 127.0.0.1 only. End task, Open file location and the speed control are
POST requests that must carry the `X-Task-Manager: 1` header (other sites cannot send it
without a CORS preflight, which the server never approves) and a localhost `Host` header
(blocks DNS rebinding). System processes (PID 4 and below) cannot be ended.

## Limitations

- Disk and network per process are not shown; Windows does not expose them cheaply.
- Startup apps and services are read-only.
- Startup folder shortcuts show the shortcut, not its target.
- The server's memory grows by about 2 KB per request because of an issue in `salivo.std.web`
  (a bare `sendText` route shows the same growth); restart it after long sessions.
