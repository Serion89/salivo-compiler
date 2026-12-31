// SPDX-License-Identifier: FSL-1.1-ALv2
//! Project templates of `spm new` / `spm init`: the `web` API package, the `game` package and the
//! `fullstack` project (a native backend serving a WebAssembly frontend). Every generated program
//! uses the standard library only (salivo.std.web, salivo.std.ui, salivo.std.game) and builds with
//! the default Stage 3 compiler. `__NAME__` is replaced by the project name.

use crate::diagnostics::CompilerError;
use std::fs;
use std::path::{Path, PathBuf};

pub const WEB_MAIN: &str = r#"module app;

// HTTP API server. Routes are registered here; handlers live in api.sal (module app.api).
// Run: spm run. PORT (default 8080) comes from the environment.

><salivo.std.runtime::{runtimeCreate, runtimeRun, runtimeShutdown, runtimeJoin, runtimeDestroy, sleep};
><salivo.std.web::{webServer, route, listen, useMiddleware, requestLogger, securityHeaders, configError};
><app.api::{health, hello};

func serve(arg: int) -> int {
    let srv = webServer();
    let a = useMiddleware(srv, requestLogger);
    let b = useMiddleware(srv, securityHeaders);
    let c = route(srv, "GET", "/api/health", health);
    let d = route(srv, "GET", "/api/hello", hello);
    let lp = listen(srv, "127.0.0.1", strint(env("PORT", "8080")));
    if (!lp.is_ok) {
        outln("listen failed: " + configError(srv));
        return 1;
    }
    outln($"listening on http://127.0.0.1:{lp.value}");
    while (true) { let z = sleep(60000); }
    return 0;
}

pub func main() -> int {
    let rt = runtimeCreate(4).value;
    let r = runtimeRun(rt, serve, 0);
    let s = runtimeShutdown(rt);
    let j = runtimeJoin(rt, 10000);
    let x = runtimeDestroy(rt);
    if (!r.is_ok || r.value != 0) { return 1; }
    return 0;
}
"#;

pub const API: &str = r#"module __MODULE__.api;

// API handlers, registered in main.sal. A handler answers with sendJson / sendText and returns 0.
// Add a file per feature area as the API grows (module __MODULE__.<area>).

><salivo.std.web::{WebCtx, sendJson, sendText};

pub func health(ctx: WebCtx) -> int { return sendJson(ctx, 200, "{\"status\":\"ok\"}"); }

pub func hello(ctx: WebCtx) -> int { return sendText(ctx, 200, "Hello from the Salivo backend!"); }
"#;

pub const GAME_MAIN: &str = r#"module app;

// A window with a square that the arrow keys move. Esc or closing the window quits.

><salivo.std.desktop::{rgba, KeyLeft, KeyRight, KeyUp, KeyDown, KeyEscape};
><salivo.std.game::{gameNew, gameOk, gameFrame, gameDelta, gameBegin, gameEnd, gameShutdown, gameQuit, keyHeld, keyPressed, drawSprite};

pub func main() -> int {
    let g = gameNew("__NAME__", 800, 600);
    if (!gameOk(g)) { return 1; }
    let mut x = 400000; // milli-pixels
    let mut y = 300000;
    while (gameFrame(g)) {
        if (keyPressed(g, KeyEscape)) { gameQuit(g); }
        let step = 300 * gameDelta(g) / 1000; // 300 pixels per second
        if (keyHeld(g, KeyLeft)) { x = x - step; }
        if (keyHeld(g, KeyRight)) { x = x + step; }
        if (keyHeld(g, KeyUp)) { y = y - step; }
        if (keyHeld(g, KeyDown)) { y = y + step; }
        gameBegin(g, rgba(20, 24, 32, 255));
        drawSprite(g, x / 1000, y / 1000, 48, 48, 0, rgba(80, 200, 255, 255), 0);
        gameEnd(g);
    }
    gameShutdown(g);
    return 0;
}
"#;

const FULLSTACK_BACKEND_MAIN: &str = r#"module backend;

// HTTP server for the whole app on one origin: the JSON API under /api (handlers in api.sal) and
// the frontend (frontend/public plus the compiled frontend/build/frontend.wasm).
// Run from backend/: spm run. PORT (default 8080) and FRONTEND_DIR (default ../frontend) come from
// the environment.

><salivo.std.runtime::{runtimeCreate, runtimeRun, runtimeShutdown, runtimeJoin, runtimeDestroy, sleep};
><salivo.std.web::{WebCtx, webServer, route, listen, useMiddleware, requestLogger, securityHeaders, serveStatic, param, configError};
><backend.api::{health, hello};

global let mut g_frontend: string = "";

func frontendWasm(ctx: WebCtx) -> int { return serveStatic(ctx, g_frontend + "/build", "frontend.wasm"); }
func frontendHome(ctx: WebCtx) -> int { return serveStatic(ctx, g_frontend + "/public", ""); }
func frontendFile(ctx: WebCtx) -> int { return serveStatic(ctx, g_frontend + "/public", param(ctx, "path")); }

func serve(arg: int) -> int {
    g_frontend = env("FRONTEND_DIR", "../frontend");
    let srv = webServer();
    let a = useMiddleware(srv, requestLogger);
    let b = useMiddleware(srv, securityHeaders);
    let c = route(srv, "GET", "/api/health", health);
    let d = route(srv, "GET", "/api/hello", hello);
    let e = route(srv, "GET", "/frontend.wasm", frontendWasm);
    let f = route(srv, "GET", "/", frontendHome);
    let k = route(srv, "GET", "/*path", frontendFile);
    let lp = listen(srv, "127.0.0.1", strint(env("PORT", "8080")));
    if (!lp.is_ok) {
        outln("listen failed: " + configError(srv));
        return 1;
    }
    outln($"listening on http://127.0.0.1:{lp.value}");
    while (true) { let z = sleep(60000); }
    return 0;
}

pub func main() -> int {
    let rt = runtimeCreate(4).value;
    let r = runtimeRun(rt, serve, 0);
    let s = runtimeShutdown(rt);
    let j = runtimeJoin(rt, 10000);
    let x = runtimeDestroy(rt);
    if (!r.is_ok || r.value != 0) { return 1; }
    return 0;
}
"#;

const FULLSTACK_FRONTEND_MAIN: &str = r#"module frontend;

// UI entry: mounts the root component into <div id="app"> of public/index.html.

><salivo.std.browser::{domById};
><salivo.std.ui::{component, mount};
><frontend.app::{App};

func main() -> int {
    mount(domById("app"), component(App, 0));
    return 0;
}
"#;

const FULLSTACK_FRONTEND_APP: &str = r#"module frontend.app;

// Root component: shows the backend's greeting (GET /api/hello) and counts clicks.
// Put each further component in its own file (module frontend.<name>).

><salivo.std.browser::{currentEvent, fetchStatus, fetchBody};
><salivo.std.ui::{signalNew, signalGet, signalSet, textSignal, textSet, uiFetch, uiEl, uiAttr, uiBind, uiOn, uiText, uiAdd};

global let mut g_count: int = 0;
global let mut g_greeting: int = 0;

func greeted(ctx: int) -> int {
    let res = currentEvent();
    if (fetchStatus(res) == 200) {
        textSet(g_greeting, fetchBody(res));
    } else {
        textSet(g_greeting, "The backend did not answer.");
    }
    return 0;
}

func increment(ctx: int) -> int {
    signalSet(g_count, signalGet(g_count) + 1);
    return 0;
}

pub func App(ctx: int) -> int {
    g_count = signalNew(0);
    g_greeting = textSignal("Asking the backend...");
    uiFetch("GET", "/api/hello", "", "", greeted);
    return <main class="app">
        <h1>"__NAME__"</h1>
        <p id="greeting">{g_greeting}</p>
        <button id="increment" on:click={increment}>"Clicked " {g_count} " times"</button>
    </main>;
}
"#;

const FULLSTACK_INDEX: &str = r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>__NAME__</title>
  <link rel="stylesheet" href="/style.css">
</head>
<body>
  <div id="app"></div>
  <script type="module">
    import { startSalivo } from "/salivo_browser.mjs";
    const bytes = await (await fetch("/frontend.wasm")).arrayBuffer();
    await startSalivo(bytes);
  </script>
</body>
</html>
"#;

const FULLSTACK_CSS: &str = r#"body { font-family: system-ui, sans-serif; margin: 0; background: #f4f6fa; color: #1d2330; }
.app { max-width: 40rem; margin: 4rem auto; padding: 2rem; background: #fff; border-radius: 12px; box-shadow: 0 2px 12px rgba(0, 0, 0, 0.08); }
button { font: inherit; padding: 0.5rem 1rem; border: 0; border-radius: 8px; background: #3b6cf6; color: #fff; cursor: pointer; }
"#;

const FULLSTACK_AGENTS: &str = r#"# __NAME__: guide for AI agents and contributors

A full-stack Salivo app: `backend/` is a native HTTP server (salivo.std.web) and `frontend/` is a
WebAssembly UI (salivo.std.ui) that the backend serves from the same origin. Keep this layout.

## Where code goes

| What | Where | Module |
| --- | --- | --- |
| Server setup: routes, middleware, listen | `backend/src/main.sal` | `backend` |
| API handlers (`func x(ctx: WebCtx) -> int`) | `backend/src/api.sal` | `backend.api` |
| More backend areas (users, orders, db access) | `backend/src/<area>.sal`, one file per area | `backend.<area>` |
| UI entry (mounts the root component) | `frontend/src/main.sal` | `frontend` |
| Components | `frontend/src/<component>.sal`, one file per component | `frontend.<component>` |
| HTML shell, CSS, images, the browser bridge | `frontend/public/` | - |
| Compiled frontend | `frontend/build/frontend.wasm` (generated, never edit) | - |

## Rules

- Every `.sal` file starts with its `module` line from the table and lives in its package's `src/`.
  Import another file of the same package with `><backend.<area>::{name};` (or `frontend.<name>`).
- The backend never imports `salivo.std.browser` or `salivo.std.ui`. The frontend never imports
  `salivo.std.web`, `salivo.std.db`, `salivo.std.fs` or `salivo.std.io`: it runs in the browser.
- The frontend talks to the backend only over HTTP (`uiFetch("GET", "/api/...", ...)`). Every API
  route starts with `/api/`; everything else is the frontend's files.
- Imports use `><` only. Types and structs are PascalCase without underscores.
- Do not add files to the project root or move code between `backend/` and `frontend/`.
- After a change, run `sf check --strict .` in each package you touched and fix every message.
- Never edit `[policy]` in a `salivo.toml`: it lists what the program must not reach. If a build is refused
  because of it, stop and ask the owner of the project.
- After changing the layout, run `spm check-layout` from the project root: it fails on any rule above.

## Build and run

```
cd frontend && sf build . --target wasm32     # frontend/build/frontend.wasm
cd ../backend && spm run                      # http://127.0.0.1:8080
```
"#;

const FULLSTACK_CLAUDE: &str =
    "# __NAME__\n\nFollow @AGENTS.md: it defines where every file of this project goes.\n";

const FULLSTACK_README: &str = r#"# __NAME__

A full-stack Salivo app: a native backend (`backend/`, salivo.std.web) serving a WebAssembly
frontend (`frontend/`, salivo.std.ui) and its JSON API from one origin.

```
cd frontend && sf build . --target wasm32
cd ../backend && spm run
```

Open http://127.0.0.1:8080. Rebuild the frontend after changing it; restart the backend after
changing it. The project layout and its rules are in AGENTS.md.
"#;

const FULLSTACK_GITIGNORE: &str = "build/\ntarget/\n";

fn manifest(name: &str, description: &str) -> String {
    format!(
        "[package]\nname = \"{}\"\nversion = \"0.1.0\"\nedition = \"2026\"\ndescription = \"{}\"\nlicense = \"MIT\"\ntype = \"bin\"\n\n[dependencies]\n",
        name, description
    )
}

fn write(path: &Path, text: &str) -> Result<(), CompilerError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(CompilerError::IoError)?;
    }
    fs::write(path, text).map_err(CompilerError::IoError)
}

/// The browser bridge (salivo_browser.mjs) shipped with the toolchain: `web/` beside `bin/` in an
/// installed SDK, `scripts/` of a source checkout (any ancestor of the running executable), else
/// the default SDK home.
pub fn browser_bridge() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        for dir in exe.ancestors().skip(1) {
            candidates.push(dir.join("web").join("salivo_browser.mjs"));
            candidates.push(dir.join("scripts").join("salivo_browser.mjs"));
        }
    }
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        candidates.push(
            Path::new(&home)
                .join(".salivo")
                .join("web")
                .join("salivo_browser.mjs"),
        );
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// A project name that is safe inside generated source text, HTML and TOML
pub fn valid_project_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == ' ')
}

/// Writes the fullstack project into `root` (which must be empty or new):
/// AGENTS.md, CLAUDE.md, README.md, .gitignore, backend/ and frontend/.
pub fn write_fullstack(root: &Path, name: &str) -> Result<(), CompilerError> {
    let bridge = browser_bridge().ok_or_else(|| {
        CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "salivo_browser.mjs not found next to the toolchain (expected <salivo home>/web): reinstall the Salivo SDK",
        ))
    })?;
    let fill = |t: &str| t.replace("__NAME__", name);
    write(&root.join("AGENTS.md"), &fill(FULLSTACK_AGENTS))?;
    write(&root.join("CLAUDE.md"), &fill(FULLSTACK_CLAUDE))?;
    write(&root.join("README.md"), &fill(FULLSTACK_README))?;
    write(&root.join(".gitignore"), FULLSTACK_GITIGNORE)?;
    write(
        &root.join("backend").join("salivo.toml"),
        &manifest("backend", &format!("{} backend", name)),
    )?;
    write(
        &root.join("backend").join("src").join("main.sal"),
        FULLSTACK_BACKEND_MAIN,
    )?;
    write(
        &root.join("backend").join("src").join("api.sal"),
        &API.replace("__MODULE__", "backend"),
    )?;
    write(
        &root.join("frontend").join("salivo.toml"),
        &manifest("frontend", &format!("{} frontend", name)),
    )?;
    write(
        &root.join("frontend").join("src").join("main.sal"),
        FULLSTACK_FRONTEND_MAIN,
    )?;
    write(
        &root.join("frontend").join("src").join("app.sal"),
        &fill(FULLSTACK_FRONTEND_APP),
    )?;
    write(
        &root.join("frontend").join("public").join("index.html"),
        &fill(FULLSTACK_INDEX),
    )?;
    write(
        &root.join("frontend").join("public").join("style.css"),
        FULLSTACK_CSS,
    )?;
    fs::copy(
        &bridge,
        root.join("frontend")
            .join("public")
            .join("salivo_browser.mjs"),
    )
    .map_err(CompilerError::IoError)?;
    Ok(())
}
