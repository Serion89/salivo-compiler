# Stage 36.3 — Production Web Framework (`salivo.std.web`)

`salivo.std.web` is the application layer on top of the Stage 36.2 HTTP/1.1 + HTTP/2 transport
(`salivo.std.http`) and the Stage 36.1 async runtime. It adds routing, request/response helpers,
middleware, CORS, rate limiting, JWS/JWT bearer authentication, authorization hooks, security
headers, request limits, handler timeouts, structured errors, request IDs, metrics and graceful
shutdown. HTTP parsing, HTTP/2 framing, HPACK, flow control and connection management stay in
Stage 36.2; the framework only uses its API.

```text
TCP ── 36.1 async I/O ── 36.2 HTTP/1.1 + HTTP/2 ── WebServer
      └─ per request: checks ─ route lookup ─ middleware chain ─ authorization ─ handler
                                                 (response path runs back through the middleware)
```

Certification: `python scripts/stage36_3.py` (report: `STAGE_36_3_VERIFICATION_REPORT.json`,
manifest: `STAGE_36_3_MANIFEST.json`).

## 1. Starting a server

```salivo
><salivo.std.web::{WebServer, WebCtx, webServer, route, listen, shutdown, sendText, param};

func hello(ctx: WebCtx) -> int { return sendText(ctx, 200, "hello " + param(ctx, "name")); }

func rootTask(arg: int) -> int {
    let srv = webServer();
    let r = route(srv, "GET", "/hello/:name", hello);
    let port = listen(srv, "0.0.0.0", 8080);      // validates the configuration first
    if (!port.is_ok) { return 1; }
    // ... serve until the application decides to stop ...
    let s = shutdown(srv);                          // graceful
    return 0;
}
```

`listen` must run inside a runtime task (`runtimeRun`). It validates the configuration, binds
and starts an accept task. HTTP/1.1 and HTTP/2 (prior knowledge) are accepted on the same port.
HTTP/1.1 requests on a connection are served in order (keep-alive, pipelining by the transport);
HTTP/2 streams run concurrently, one task each.

Handlers and middleware are ordinary functions `func f(ctx: WebCtx) -> int` passed by name. The
framework calls them through the runtime intrinsic `rtaiocall` (ABI 36300).

**Lifetime.** Stage 3 frees a local `Vec` or struct-with-`Vec` value when its scope ends unless
it is returned or stored in a struct literal. Keep the `WebServer` in the task that calls
`shutdown` (or return it from the function that builds it); do not let the builder's scope end
while the server runs. `useJwt` copies the verifier, so a verifier built in a helper is safe.

**Compiler requirement.** The framework relies on structs being shared references (a middleware
changes the request context another function reads). That is the semantics of the Stage 3
compiler, which `sf build` / `sf run` use by default. The legacy Rust backend
(`--compiler rust`, and packages built by `spm`) copies structs by value and cannot compile the
framework; use single-file builds with the default compiler.

## 2. Routing

`route(srv, method, pattern, handler)` returns the route id.

| Segment | Meaning | Example |
|---|---|---|
| `users` | static text, compared exactly | `/users/me` |
| `:name` | one segment, percent-decoded into `param(ctx, "name")` | `/users/:id` |
| `*name` | the rest of the path (last segment only), decoded | `/files/*path` |

* Methods: GET, POST, PUT, PATCH, DELETE, HEAD, OPTIONS, CONNECT. HEAD falls back to the GET
  route (the transport sends no body).
* **Precedence** is decided segment by segment: static > parameter > wildcard. `/users/me`
  beats `/users/:id`, which beats `/users/*rest`, regardless of registration order.
* **Duplicates** (same method and shape, e.g. `/users/:id` and `/users/:other`) are refused
  with `DuplicateRoute`; nothing is overwritten. Malformed patterns give `InvalidRoute`.
* No match: **404**. A path that matches with another method: **405** with `Allow`.
* A request path containing a `.`/`..` segment (raw or percent-encoded), a backslash, a
  malformed escape or `%00` is answered **400** before routing. Parameters are decoded once
  (`%252e` stays `%2e`).

## 3. Requests

`reqMethod`, `reqPath`, `reqQuery`, `queryParam(ctx, name)`, `reqHeader(ctx, name)`,
`reqHeaderCount`, `reqHost`, `reqScheme`, `reqProtocol`, `clientIp`, `requestId`, `param`.

Bodies: `readText(ctx)` reads the body as text up to the body limit (`BodyTooLarge` beyond it,
checked against `Content-Length` before reading); `readJson(ctx)` also requires
`Content-Type: application/json` (else 415) and valid JSON within the depth limit (else 400);
`statusFor(error)` maps the error to 413/415/400. For streaming or binary bodies use
`reqStream(ctx)` with the zero-copy Stage 36.2 calls (`nextChunk`, `chunkByte`, `readBody`).
`readText` copies each 16 KiB piece once into the result string; nothing else copies bodies.

## 4. Responses

| Call | Behaviour |
|---|---|
| `sendText(ctx, status, text)` | fixed-length response; `text/plain; charset=utf-8` unless set |
| `sendJson(ctx, status, json)` | validates `json` first; invalid JSON is never sent (the request fails with 500) |
| `sendStatus(ctx, status)` | empty body |
| `sendError(ctx, status, message)` | structured error (§10) |
| `streamStart` / `streamText` / `streamBuffer` / `streamEnd` | chunked (HTTP/1.1) or DATA frames (HTTP/2) with transport backpressure; nothing is accumulated |
| `serveStatic(ctx, root, path)` | one file below `root` (an app's frontend): `""` or a trailing `/` means `index.html`; `.`/`..` segments, `\`, `:` and a leading `/` are refused (404, like missing files and directories); Content-Type from the extension; binary-safe. Route `GET /` with `""` and `GET /*path` with `param(ctx, "path")` (a wildcard never matches `/`). Tested by `tests/stage36_3/web_static.sal` |
| `setHeader(ctx, name, value)` | replaces an earlier value; names/values are validated (CR, LF, NUL refused); framing headers (`content-length`, `transfer-encoding`, `connection`, ...) are refused |
| `appendHeaderToken(ctx, name, token)` | adds to a comma list (e.g. `Vary`) once |

204, 205 and 304 never carry a body; a second response on one request is refused. Response
headers set by middleware before the handler answers are sent with the head.

## 5. Middleware

`useMiddleware(srv, f)` appends `f`. Order is the onion model:

```text
first registered → first inbound, last outbound
request ─ A ─ B ─ handler ─ B ─ A ─ response
```

A middleware calls `next(ctx)` to continue and may run code after it returns (logging,
metrics). Returning an HTTP status (400..599) without calling `next` short-circuits: the
framework answers with a structured error. Built-in middleware:

| Middleware | Purpose |
|---|---|
| `requestLogger` | one line per request: id, method, path, status, latency |
| `securityHeaders` | §8 |
| `cors` | §6 |
| `rateLimiter` | §7 |
| `authenticate` | §9 |

Recommended order: `requestLogger`, `securityHeaders`, `cors`, `rateLimiter`, `authenticate`.
Request IDs, request limits, routing, authorization, timeouts, error conversion and metrics are
part of the framework core and always run.

## 6. CORS

```salivo
let a = corsAllowOrigin(srv, "https://shop.example.com");   // exact origin, lowercase, no path
corsAllowCredentials(srv, true);
let b = corsAllowMethods(srv, "GET, POST");
let c = corsAllowHeaders(srv, "authorization, content-type");
let d = corsExposeHeaders(srv, "x-request-id");
let e = corsMaxAge(srv, 600);
let f = useMiddleware(srv, cors);
```

* Only allowlisted origins are granted (`Access-Control-Allow-Origin: <origin>`); an origin is
  never reflected otherwise. Look-alike origins (`https://shop.example.com.evil.example`),
  `null`, other cases and duplicated `Origin` headers are not granted.
* `corsAllowAnyOrigin` answers `*`. Combining it with credentials is a configuration error:
  `listen` refuses to start.
* Preflight (`OPTIONS` + `Access-Control-Request-Method`): the method and every requested
  header must be allowed, otherwise **403** without any CORS grant; allowed preflights get
  **204** with `Allow-Methods`, `Allow-Headers`, `Max-Age` and (if configured) credentials.
* `Vary: Origin` is added whenever the answer depends on the origin.

## 7. Rate limiting

```salivo
// 100 requests per second per client IP, at most 100000 tracked clients
let r = rateLimit(srv, 100, 1000, identityIp(), "", 0, 100000);
let m = useMiddleware(srv, rateLimiter);
```

* Algorithm: fixed window per identity. The check-and-count is atomic under one mutex, so
  concurrent requests cannot exceed the limit (tested with 40 simultaneous requests).
* Identity (explicit): `identityIp()`, `identitySubject()` (the JWT `sub`; falls back to the IP
  for anonymous requests; requires authentication to be configured and `rateLimiter` to run
  after `authenticate`), `identityHeader()` with a header name (an API key; values over 256
  bytes fall back to the IP), `identityCustom()` with a function that calls `setRateKey`.
* Responses carry `RateLimit-Limit` and `RateLimit-Remaining`; refusals are **429** with
  `Retry-After` (seconds until the window resets) and `RateLimit-Reset`.
* Memory is bounded by the configured identity count. Identities whose window ended are
  swept; when every slot holds a live identity, a new identity is refused with 429 (fail
  closed) instead of evicting a live counter.
* Identities are stored as a 60-bit SHA-256 prefix, not as text (so no request data outlives
  the request). Two identities with the same prefix would share a window; with 60 bits this
  needs about 2^30 tracked identities to become likely.
* Token bucket is not provided.

## HTTPS (since 1.3.36)

`useTls(srv, cfg)` before `listen`, with settings of `tlsServerFiles` or `tlsServerConfig`, serves HTTP/2 and HTTP/1.1 over TLS. Linux and Windows. Examples and limits: `STD_TLS.md`.

## 8. Security headers

`securityHeaders` sends `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY` and
`Referrer-Policy: no-referrer` by default. Deployment-specific headers are off until configured:
`securityPolicy(srv, frame, referrer, csp)` sets the frame policy, referrer policy and
`Content-Security-Policy`; `hsts(srv, maxAge, includeSubdomains, preload)` enables
`Strict-Transport-Security` (only for deployments reached over HTTPS; preload requires one year
and `includeSubDomains`). Each header is set once; a handler's `setHeader` replaces it.

## 9. Authentication (JWS / JWT)

```salivo
let v = jwtVerifier();
let k = jwtAddKey(v, "2026-09", "HS256", secretFromEnvironment);   // JWK "k", base64url, >= 32 bytes
jwtIssuer(v, "https://auth.example.com");
jwtAudience(v, "orders-api");
let l = jwtLeeway(v, 30);                                         // clock skew, seconds
let u = useJwt(srv, v);
let m = useMiddleware(srv, authenticate);
```

**Supported algorithm: HS256** (HMAC-SHA-256), with signing (`jwtSign`) and verification
(`jwtVerify`), checked against the RFC 7515 Appendix A.1 vector and against tokens signed by
Python's `hmac`. **Not supported** (the Salivo crypto runtime has no primitive for them, so they
are refused, never "accepted by name"): RS256/PS256/ES256/EdDSA (no asymmetric primitive) and
HS384/HS512 (no SHA-384/512 HMAC). `alg: none` is always refused. There is no asymmetric
verification path yet; deployments that need public-key tokens must terminate them elsewhere.

Verification order (`jwtVerify(v, token, now)`):

1. size limit (8 KiB), exactly three non-empty base64url segments (strict: no padding, canonical);
2. protected header: a JSON object without duplicate members; `alg` must be a string in the
   verifier's allowlist (`none` refused in any case); `crit`, `jku`, `jwk`, `x5u`, `x5c` are refused
   (no key is ever fetched or taken from the token); `typ`, if present, must be `JWT`/`at+jwt`;
3. key: `kid` must name a key of the configured set (unknown kids are refused; a token without
   `kid` is accepted only when the set has exactly one key). The key's algorithm must equal the
   token's (algorithm confusion is impossible: an RS256 header never reaches an HMAC key);
4. signature: HMAC-SHA-256 over `header.payload`, compared in constant time;
5. claims (after the signature, still untrusted): `exp` (required by default), `nbf`, `iat`
   (at most `leeway + maxFutureIat` in the future) must be integer NumericDates; `iss` and `aud`
   (string or array) must match when configured; `sub`, `jti`, `scope` must be strings; `roles`
   a string or an array of strings. Leeway applies to `exp`, `nbf` and `iat` alike.

**Clock.** Verification takes `now` explicitly. The server gets it from `setClock(srv, f)`
(default `systemClock`, wall-clock seconds); tests install a fixed clock.

**Middleware.** `authenticate`: no `Authorization` header → the request continues anonymously
(routes that need an identity answer 401). A header that is not exactly `Bearer <token>` (scheme
case-insensitive, one space, no trailing data, one header) or a token that fails verification →
**401** with `WWW-Authenticate: Bearer error="invalid_token"`; the body never says why. On
success `subject`, `issuer`, `tokenId` (`jti`), `tokenExpires`, `tokenKeyId`, `claim(name)`,
`hasScope`, `hasRole` describe the identity.

**Key management.** Keys are added at startup from configuration or a secret store — never
hard-coded (the example reads `WEB_API_KEY`). Rotation: add the new key under a new `kid`, sign
with it, remove the old key from the next deployment. Key bytes containing 0 are not supported.

**Replay protection** is not provided by the framework: a valid signature does not prevent
replay. `tokenId(ctx)` exposes `jti` (and `tokenExpires` its lifetime) so an application can
keep a bounded replay cache.

## 10. Authorization

Authentication answers *who*; authorization answers *may they*. Route hooks:

| Hook | Refusal |
|---|---|
| `requireAuth(srv, routeId)` | 401 without an identity |
| `requireScope(srv, routeId, "orders:write")` | 403 (`insufficient_scope`) |
| `requireRole(srv, routeId, "ops")` | 403 |
| `requirePolicy(srv, routeId, policy)` | 403 unless `policy(ctx)` returns 1 |

Roles and scopes are application strings; the framework hard-codes none. A route with an
identity requirement on a server without `useJwt` is a configuration error.

## 11. Errors

Handlers return 0 after answering, or an HTTP status to let the framework answer:

```json
{"error":{"status":404,"message":"Not Found"},"requestId":"4e5bef0cfb79-3"}
```

with `Content-Type: application/json` and `Cache-Control: no-store`. Messages are the standard
reason phrases unless the application passes its own; no stack traces, keys, paths or
verification details are included. A handler that returns without answering gets **500**
(never an empty success). `onError(srv, f)` installs a renderer that sees `errorStatus` and
`errorMessage`; if it does not answer, the default body is sent. Transport errors (a client that
went away) end the request without corrupting the connection.

**A panic in a handler or middleware** (`panic`, a failed `assert`, an index out of bounds, a division
by zero) ends that request with **500**; the message and the call stack go to the server's log, and all
other requests go on. The request's memory is freed, and its database connections go back to the pool
(an open transaction is rolled back). Salivo has no unwinding, so `drop` functions do not run:
a mutex the handler held stays locked, and files or sockets it opened stay open. A panic in
a task that the handler started ends only that task, and `join` reports it as failed. A panic in a
blocking job (`rtaioblocking`), in a thread, or in a task that no handler started ends the process.

Statuses produced by the framework: 400, 401, 403, 404, 405, 413, 414, 415 (via `readJson`),
429, 431, 500, 501, 503 (handler timeout, concurrency limit); 408 is produced by the transport
for header timeouts.

## 12. Request limits

`setLimits(srv, maxBody, maxHeaders, maxHeaderBytes, maxUri)` and
`setParseLimits(srv, maxParams, maxJsonDepth, maxConcurrent)`. Body, header count, header
bytes and request-line limits are installed on every connection, so the transport enforces them
on the wire before any allocation (413 / 431 / 414 on HTTP/1.1, stream errors on HTTP/2); the
framework re-checks them per request for HTTP/2. `maxParams` bounds route patterns;
`maxJsonDepth` bounds `readJson`/`sendJson`; `maxConcurrent` answers 503 beyond the number of
requests in flight. Defaults: 1 MiB body, 100 headers, 16 KiB of headers, 8 KiB URI, 16
parameters, depth 32, 10000 concurrent requests.

## 13. Timeouts

`setTimeouts(srv, header, idle, read, write, request, shutdown)` (milliseconds). Header, idle,
read and write timeouts are the transport's (timer driven). `request` bounds the handler: each
request's middleware + handler run in their own task; when the deadline passes the runtime
cancels that task, the framework waits until it has actually stopped, and answers 503 (or resets
a response that was already streaming). Cancellation is cooperative: the handler observes it at
its next suspension point (sleep, I/O); a handler that computes without suspending cannot be
interrupted.

## 14. Graceful shutdown

`shutdown(srv)`:

1. stops accepting (listener closed; late accepts are closed);
2. HTTP/2 connections get GOAWAY (no new streams); idle HTTP/1.1 keep-alive connections are
   closed; busy ones close after their current response (`Connection: close`);
3. waits for active requests and connections, up to the shutdown timeout;
4. then cancels the remaining handler tasks and closes every connection;
5. returns the number of requests it had to cancel.

## 15. Observability

Every request gets an ID: a valid incoming `X-Request-ID` (1–64 of `[A-Za-z0-9._-]`, one
header) is kept, anything else is replaced by `<random prefix>-<counter>`. It is returned in
`X-Request-ID` and in error bodies. `metric(srv, key)` / `metricsText(srv)` (Prometheus text):
requests, active requests, responses by class, rate-limited requests, authentication failures,
latency total/max, timeouts, open connections.

## 16. Request heaps (memory)

Every request runs in its own task with its own heap: the request context, strings, JSON,
claims and response headers it allocates are all freed when the request ends, so memory stays
flat however long the server runs (the benchmark's 20,000-request soak grows the working set by
0 bytes). The runtime swaps the Stage 3 allocator's state per task (`rtaioheap`, ABI 36300), and
the handler task borrows its request's heap while it runs.

Rules for handlers:

* Data built while handling a request is freed when the request ends. To keep a string (a cache,
  a global, a value for a background task) copy it out with `keepText(ctx, s)`.
* Integers, atomics and runtime handles are never affected.
* Server state the framework shares between requests (rate-limit table, task registry) is
  allocated before `listen` and never grows during requests.
* Allocations above 64 KiB (for example `readText` of a large body) come from the general heap
  and are freed by their owner, not when the request ends (after a panic they are freed with the
  request); stream large bodies instead.
* A blocking job a handler waits for (`rtaioblocking(job, arg)`) works in the request's heap, so it may
  store new structs and strings in its argument.

## 17. Concurrency

Request state (`WebCtx`) is per request. Shared state: the router and middleware list are
written only before `listen`; the rate-limit table and connection/task registries are guarded
by mutexes; metrics and request-ID counters are atomics; configuration is read-only after
`listen`.

## 18. Known limitations

* HS256 only (see §9); no token bucket; no static file serving (a `*path` parameter is
  traversal-checked, but serving files is left to the application).
* `readText` rejects bodies containing NUL bytes (strings are NUL-terminated); use the stream
  API for binary data.
