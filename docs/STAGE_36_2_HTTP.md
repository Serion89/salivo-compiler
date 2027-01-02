# Stage 36.2 — HTTP/1.1 + HTTP/2 with Zero-Copy Body Paths

Stage 36.2 adds `salivo.std.http`, an HTTP/1.1 and HTTP/2 transport that runs on the
Stage 36.1 async runtime. Body and data paths are zero-copy where lifetimes permit (section 5
lists exactly which); header blocks, decoded HTTP/2 headers and small bodies are copied.
It is the protocol layer, not a web framework. Routing, middleware
and server lifecycle belong to Stage 36.3.

`python scripts/stage36_2.py` certifies the stage. It writes the measured results to
`STAGE_36_2_VERIFICATION_REPORT.json`.

## 1. Architecture

```
Salivo application
   │  salivo.std.http  (std/http.sal: HttpConn, HttpStream, Result<_, HttpError>)
   │  rtaiohttp* intrinsics, declared in salivo_aio_abi.def next to the runtime ABI
   ▼
salivo_aio_http.inc ── included by salivo_aio_runtime.c
   │  connection manager   HTTP/1.1 engine            HTTP/2 engine
   │  (HConn, handles)     incremental parser         frame parser / serializer
   │                       serializer, chunked codec  streams, flow control, HPACK
   │  pooled, reference-counted receive segments (HSeg) and views
   ▼
Stage 36.1 runtime: tasks, reactor, timers, cancellation
   │  salivo_aio_read / salivo_aio_write / salivo_aio_close  (the portable transport)
   ▼
TCP (IOCP on Windows, epoll on Linux, poll(2) on macOS)
```

- **One scheduler.** The HTTP layer has no threads or event loop of its own. Blocking
  operations suspend the calling task through 36.1 waiters. The one HTTP/2 background activity
  is an ordinary runtime task: one reader per connection.
- **One socket abstraction.** All I/O goes through the 36.1 stream handle, so the HTTP code
  contains no platform-specific code.
- **One definition of the ABI.** The 27 `rtaiohttp*` functions and 12 HTTP error codes are rows
  in `crates/salivo_backend/src/salivo_aio_abi.def`. The host compiler, the self-hosted
  compiler, the unsupported-platform stubs and both certification scripts all read that file.
  The compiler has no HTTP special cases.

## 2. API (`salivo.std.http`)

| Group | Functions |
|---|---|
| Connections | `httpServer(stream, proto)`, `httpClient(stream, proto)`, `httpConnect(host, port, proto)`, `httpsConnect(host, port, cfg)` (1.3.36, see `STD_TLS.md`), `setAuthority`, `setLimit`, `setDefaultLimit`, `httpClose`, `goaway`, `ping`, `connProtocol`, `openStreams`, `requestsServed`, `connInfo` |
| Server exchanges | `nextRequest(conn)`, then `respond(s, status, length)`, `writeBody`, `writeText`, `finish`, or `respondText(s, status, text)` |
| Client exchanges | `request(conn, method, target)`, `addHeader`, `sendRequest(s, length)`, `writeBody`, `finish`, `awaitResponse(s)` |
| Inbound head | `method`, `target`, `path`, `query`, `authority`, `scheme`, `reason`, `protocolName`, `version`, `targetForm`, `status`, `contentLength`, `keepAlive`, `streamId`, `header`, `headerN`, `headerCount`, `hasHeader`, `fieldCount`, `headerAt`, `trailer` |
| Inbound body | `readBody(s, buf, max)` (copies), `nextChunk(s)` + `chunkByte(s, i)` (zero-copy view), `readAll(s, buf)` |
| Lifecycle | `resetStream(s, code)`, `freeStream(s)`, `httpStat(key)`, `enableHttpStats(on)` |
| Typed views | `HttpRequest` (`requestOf`, `requestMethod` → `HttpMethod`, `requestTarget`, `requestPath`, `requestQuery`, `requestHeaders`, `requestBody`), `HttpResponse` (`responseOf`, `responseStatus` → `HttpStatus`, `responseHeaders`, `responseBody`), `HttpHeaders` (`headersGet`, `headersGetN`, `headersCount`, `headersHas`, `headersLen`, `headersAt`), `HttpBody` (`bodyRead`, `bodyNext`, `bodyByte`, `bodyTrailer`), `statusClass`, `isSuccess` |

`proto` is `protoAuto()` (server only: detects the HTTP/2 connection preface), `protoHttp1()` or
`protoHttp2()` (HTTP/2 with prior knowledge, also called h2c).

The typed views (`HttpRequest`, `HttpResponse`, `HttpHeaders`, `HttpBody`) share the
exchange's handle: they add no state and copy nothing.

**Host.** An HTTP/1.1 client request must carry `Host`. A connection created with `httpConnect`,
or given `setAuthority(conn, "host:port")`, supplies it automatically, and HTTP/2 uses it as
`:authority`. A `host` header added to a request overrides it. Without either, sending the
request fails with `InvalidArgument` instead of producing a request the server would reject.

An `HttpStream` is a single exchange, and both protocols use the same type:

- **Server:** the request comes in and the application writes the response.
- **Client:** the application writes the request and the response comes in.

Stage 36.3 can therefore build one request/response model on top of both protocols.

```salivo
func serve(h: int) -> int {
    let c = httpServer(TcpStream { handle: h }, protoAuto()).value;
    let mut open = true;
    while (open) {
        let r = nextRequest(c);
        if (r.is_ok) {
            let x = respondText(r.value, 200, "hello " + path(r.value));
            let f = freeStream(r.value);
        } else { open = false; }        // Err(Eof): the peer is done
    }
    let q = httpClose(c);
    return 0;
}
```

**Outbound framing belongs to the transport.** The length passed to `respond`/`sendRequest`
decides the framing:

| Length | Result |
|---|---|
| `length >= 0` | `content-length` |
| `-1` on HTTP/1.1 | `transfer-encoding: chunked` |
| `-1` on HTTP/1.0 | a close-delimited body |
| `-1` on HTTP/2 | `DATA` frames |

- **Framing headers.** `addHeader` rejects `Content-Length` and `Transfer-Encoding`, so the
  application cannot contradict the framing.
- **Header injection.** It also rejects CR, LF, NUL and other control characters, which blocks
  header injection and response splitting.
- **Body-less responses.** For `HEAD`, 204 and 304 the head is sent and body writes are
  discarded.
- **Interim responses.** A 1xx status sends an interim response; 101 (protocol upgrade) is refused.
- **`Connection: close`.** It is honored; other connection-specific fields are left out of
  HTTP/2 output.

**Errors.** `HttpError` covers these cases:

- **Parsing and framing:** `BadMessage`, `InvalidHeader`, `InvalidFraming`, `HeaderTooLarge`,
  `BodyTooLarge`, `VersionNotSupported`.
- **HTTP/2 protocol:** `ProtocolError`, `StreamReset`, `FlowControl`, `Compression`,
  `Refused`, `GoingAway`.
- **From the runtime:** `Eof`, `Timeout`, `Cancelled`, `Closed`, `InvalidArgument`,
  `InvalidHandle`, `Shutdown`, `Full`, `Io`, `Unsupported`.

HTTP errors use ABI codes −18…−29, kept separate from OS errors. `httpErrorName(code)` names a code.

## 3. HTTP/1.1

**Parser.** Parsing is incremental and byte-level (`h1_parse`), with states
`START → METHOD → TARGET → VERSION → HEADER-NAME → OWS → VALUE → CRLF → END`. A request may
arrive in any fragmentation, down to one byte per packet. State lives in the connection, and
field positions are offsets from the start of the head, so parsing never restarts. The tests
send heads in 7-byte pieces and a chunked body plus trailer one byte at a time.

**Validation (fail closed).** The parser enforces these rules:

- **Tokens.** The method and field names must be `tchar` tokens.
- **Target.** The request target is printable ASCII with no spaces.
- **Version.** It must be `HTTP/d.d`. Major version ≠ 1 gets 505; anything else malformed gets 400.
- **Field values.** Values may not contain CR, LF, NUL or other controls. Bare LF, obs-fold,
  whitespace before the colon and missing colons are all rejected.
- **Host.** HTTP/1.1 requires exactly one `Host` field.
- **Target forms.** The parser recognizes all four: origin (`/p?q`), absolute
  (`http://h/p`; `path()` strips the scheme and authority), authority (`CONNECT` only) and
  asterisk (`OPTIONS` only).

**Framing contract.** There is exactly one interpretation, and anything ambiguous is rejected:

| Input | Result |
|---|---|
| `Transfer-Encoding` and `Content-Length` together | 400 (request smuggling) |
| two `Content-Length` fields, even identical ones; lists; signs; whitespace inside; hex | 400 |
| `Transfer-Encoding` other than exactly `chunked` | 501 for an unknown coding token, 400 for a list |
| `Transfer-Encoding` twice, or in an HTTP/1.0 request | 400 |
| `Content-Length` above the body limit | 413 |
| chunk size that is not hex, overflows, or exceeds the chunk limit; missing CRLF after chunk data; bare LF; control bytes in a chunk extension; malformed trailer | 400 |

A request that fails to parse gets a minimal response with `connection: close`:
400/413/414/431/501/505. The connection then closes with a lingering close, which half-closes
and drains for up to 1 s so the response is not destroyed by a TCP reset.

**Chunked coding** is a second byte-level state machine: `SIZE`, `EXT`, `DATA`, `DATA-CRLF`,
`TRAILER`, `END`. Extensions are validated and ignored. Trailers are kept and available through
`trailer(s, name)` once the body has ended.

**Keep-alive.** An HTTP/1.1 connection stays open unless `Connection: close` is present. HTTP/1.0
stays open only with `Connection: keep-alive`. The next request is read when the application
calls `nextRequest` again, reusing the same socket and receive buffer. A request body the
application did not read is drained, up to 64 KiB (`limitDrain`); a larger unread body closes
the connection instead.

**Pipelining.** Requests that arrive together are answered strictly in order, because a
connection has one exchange in progress. `nextRequest` returns `InvalidArgument` until the
current response is finished.

**Expect.** For `Expect: 100-continue`, the server sends `100 Continue` automatically the first
time the application reads the body.

**Responses (client side).** The client skips 1xx interim responses. HEAD, 1xx, 204 and 304
responses have no body. A response with neither framing header is read until the connection
closes.

## 4. HTTP/2

- **Connection setup.** A server detects the preface itself (`protoAuto`) or is told to use
  HTTP/2 (`protoHttp2`). A client uses prior knowledge. Each side sends its SETTINGS
  immediately, and the peer's first frame must be SETTINGS.
- **Frame parser.** An incremental state machine reads the 9-byte frame header (which may be
  split across reads) and then the payload. Checks made before any payload is accepted:
  - the frame is no larger than `SETTINGS_MAX_FRAME_SIZE` (FRAME_SIZE_ERROR otherwise)
  - the stream id is valid for the frame type
  - fixed lengths match (PING 8, RST_STREAM 4, WINDOW_UPDATE 4, PRIORITY 5, SETTINGS a
    multiple of 6)
  - padding is not longer than the frame
  - nothing is interleaved inside a header block
- **Frames handled.**

  | Frame | Handling |
  |---|---|
  | DATA, HEADERS + CONTINUATION, RST_STREAM, SETTINGS (+ACK), PING (+ACK), GOAWAY, WINDOW_UPDATE | fully implemented |
  | PRIORITY | validated (length, self-dependency) and otherwise ignored, as RFC 9113 §5.3.2 allows |
  | PUSH_PROMISE | never sent (`SETTINGS_ENABLE_PUSH = 0`); received, it is a PROTOCOL_ERROR |
  | unknown types | ignored, as the RFC requires |
- **Streams.** Each stream is one `HttpStream`. Its state is the pair (local end, remote end) plus
  `reset`, which maps onto idle → open → half-closed → closed. The connection's stream table
  holds one reference per open stream. Stream ids from the client must increase, and a HEADERS
  frame on a closed stream is STREAM_CLOSED.
- **Stream limits.** The server refuses streams beyond `limitStreams` (default 100) with
  REFUSED_STREAM. A client waits for a free slot below the peer's `MAX_CONCURRENT_STREAMS`.
- **Request validation (RFC 9113 §8).** Violations reset the stream with PROTOCOL_ERROR:
  - all required pseudo-headers present (none of the others for CONNECT)
  - pseudo-headers only before regular fields, with no duplicates or unknown ones
  - field names in lowercase
  - no connection-specific fields
  - `te` only as `trailers`
  - no CR/LF/NUL or leading/trailing whitespace in values
  - `content-length` equal to the DATA actually received
- **Multiplexing.** The reader task routes frames under the connection lock. Handlers run in
  their own tasks and never wait on one another: a 300 ms request does not delay 99 fast ones
  on the same connection (test G).
- **Writes.** A connection-level write token orders frames on the wire. It is not a lock: tasks
  waiting for it are parked, and the connection lock is never held during I/O or user code.
- **Control frames.** Frames generated by the reader (SETTINGS ACK, PING ACK, WINDOW_UPDATE,
  RST_STREAM, GOAWAY) go into a bounded queue (`limitControlQueue`, 16 KiB). Whoever next
  holds the token sends them first. A peer that fills the queue receives GOAWAY
  ENHANCE_YOUR_CALM.
- **Flow control.** Both directions have connection and stream windows, each enforced
  separately:
  - **Receive side.** DATA that exceeds a window is a FLOW_CONTROL_ERROR: a connection error
    for the connection window, RST_STREAM for a stream window.
  - **Stream credit.** A stream gets credit back (WINDOW_UPDATE) only after the application has
    consumed the data, once half the window has been read. A slow consumer therefore stops
    its peer after one window.
  - **Connection credit.** The connection window gets credit back as data arrives. Memory is
    still bounded by (stream window × concurrent streams), and one slow stream cannot starve
    the others.
  - **Send side.** `writeBody` suspends until both windows permit. `SETTINGS_INITIAL_WINDOW_SIZE`
    changes adjust every open stream. A window pushed above 2³¹−1 is a FLOW_CONTROL_ERROR.
  - **Initial window.** Until the peer acknowledges our SETTINGS, the receive window stays at
    the protocol default, so a peer that has not seen our smaller window yet is not
    penalized.
- **SETTINGS.** All six standard settings are validated:
  - ENABLE_PUSH above 1 (or 1 sent by a server) → PROTOCOL_ERROR
  - INITIAL_WINDOW_SIZE above 2³¹−1 → FLOW_CONTROL_ERROR
  - MAX_FRAME_SIZE outside 16384…16777215 → PROTOCOL_ERROR
  - MAX_CONCURRENT_STREAMS and HEADER_TABLE_SIZE are applied; MAX_HEADER_LIST_SIZE is
    advisory
  - a SETTINGS ACK that carries a payload → FRAME_SIZE_ERROR

  Unknown settings are ignored.
- **RST_STREAM.** A reset releases the stream's buffered DATA, wakes its waiter once, removes
  the stream from the accept queue if it was never accepted, and drops the table reference.
  Resetting twice has no effect.
  - **Application reset.** `resetStream(s, code)` sends RST_STREAM with that code.
  - **Freeing an unfinished stream.** It sends CANCEL, or NO_ERROR when the response was
    complete but the request body was not.
  - **Peer resets.** They are counted. More than 1000 per connection (`limitPeerResets`) is
    treated as rapid-reset abuse and answered with GOAWAY ENHANCE_YOUR_CALM.
- **GOAWAY.** `goaway(conn, code)` sends GOAWAY with the last stream id processed.
  - **Server side.** No new streams are accepted, streams already accepted run to completion,
    and `nextRequest` returns `Eof` once the queue is empty.
  - **Client side.** A received GOAWAY fails new requests with `GoingAway` and streams above the
    last id with `Refused`.
  - **Protocol errors.** The connection sends GOAWAY with the error code, then lingers and
    closes. The reader task owns that close, so the GOAWAY reaches the peer even if the
    application closes the connection at the same moment.
- **PING.** `ping(conn)` sends a PING and waits for the ACK, returning the round trip in µs.
  The answer comes back through the reader task, so no thread or task is started per ping.
  Received PINGs are answered from the control queue.

### HPACK (RFC 7541)

- **Decoder.** The decoder implements the whole of RFC 7541:
  - the static table and a dynamic table with eviction
  - indexed representations, and literals with incremental indexing, without indexing and
    never indexed
  - table size updates, which are accepted only at the start of a block and only up to 4096
  - integers with overflow protection (at most 2²⁸)
  - Huffman decoding with canonical tables built from the 257 code lengths in RFC 7541
    Appendix B; EOS inside a string and bad padding are rejected
- **Tested vectors.** The RFC's C.4.1–C.4.3 requests, which exercise Huffman coding and the
  dynamic table, are decoded end to end over a real connection.
- **Encoder.** It emits static-table indexes and literals without indexing, Huffman-coded when
  that is shorter. It keeps no dynamic state, so frames can be encoded in any order and the
  peer's table size never matters.
- **Bomb defenses.** Enforced before anything large is allocated:
  - a compressed header block is limited to `limitHeaderBytes` (32 KiB), plus a CONTINUATION
    cap; exceeding it is GOAWAY ENHANCE_YOUR_CALM
  - a decoded string cannot be longer than the compressed input × 8/5 into a fixed scratch
    buffer
  - the decoded header list is limited to `limitHeaderList` (32 KiB, RFC accounting of
    name + value + 32 per field) and `limitHeaderCount`

  Past those limits, decoding continues without storing anything, to keep the dynamic table
  in sync, and the stream is refused (RST ENHANCE_YOUR_CALM).
- **Dynamic table limit.** The dynamic table is capped at 4096 bytes. Any decoding failure is a
  COMPRESSION_ERROR on the connection.

## 5. Zero-copy design: what is guaranteed

Received bytes land in **segments**: reference-counted blocks from the buffer pool. A **view**
is a segment reference plus offset and length.

| Path | Copies of application-visible bytes |
|---|---|
| socket → receive segment | the kernel copy (unavoidable) |
| HTTP/1.1 request line, target, header names and values | **0**. The parser records offsets into the segment. |
| HTTP/1.1 body (fixed, chunked, close-delimited) via `nextChunk` | **0**. Each piece is a view into the segment. |
| HTTP/2 DATA ≥ 4 KiB via `nextChunk` | **0**. The piece is a view. |
| response/request body writes above 4 KiB (`writeBody`) | **0**. Bytes go to the socket straight from the caller's buffer. |

Copies that remain, each for a stated reason and each counted:

| Copy | Reason | Counter |
|---|---|---|
| partial HTTP/1.1 head moved to a new segment | the head crossed the end of a segment and must stay contiguous | parse copies (`httpStat(4)`), relocations (`18`) |
| `header()`, `method()`, `path()`, … | a Salivo `string` is an owned NUL-terminated value, so the view is promoted to owned memory | header copies (`5`) |
| HTTP/2 header fields | HPACK decoding produces new bytes (Huffman, table references) that are stored once per exchange | header copies (`5`) |
| HTTP/1.1 trailers | they arrive after the body, when the head segment is no longer current | header copies (`5`) |
| `readBody` | the caller asked for the bytes in its own buffer | body copies (`6`) |
| HTTP/2 DATA pieces < 4 KiB | small pieces are merged into 4 KiB owned blocks, so a flood of tiny frames can neither pin a segment per frame nor allocate one node per frame | body copies (`6`) |
| heads, chunk-size lines, small bodies (≤ 4 KiB) | several small pieces are joined into one write | serialization copies (`7`) |

Measured on a C2-compiled build:

| Transfer | Bytes delivered as views | Bytes copied | New receive segments |
|---|---|---|---|
| 8 MiB POST (`tests/stage36_2/http1.sal`) | 8,388,608 | 15 | 0 |
| 32 MiB upload (`examples/stage36_2/streaming_upload.sal`) | 33,554,432 | 8 | 2 |

Serving 128 × 1 MiB HTTP/1.1 responses copied 99 bytes per response, all of it head
serialization.

**Lifetimes.** A view keeps its segment alive through the reference count. An exchange holds its
head segment, and the current `nextChunk` view holds its segment until the next call or
`freeStream`. The receive path only ever writes to fresh space at the end of a segment, and
reuses a segment in place only when nobody else references it. A view therefore can never
see its bytes replaced. Strings that the accessors hand to Salivo are owned copies and live
on after segments are recycled (tested).

**Buffer pool.** There are three size classes, each with an explicit cache limit:

| Class | Cached at most |
|---|---|
| 4 KiB | 64 |
| 16 KiB | 128 |
| 64 KiB | 16 |

At most about 3.3 MiB is cached per process; larger requests are allocated exactly and freed.
`httpStat` reports allocations (0), pool hits (1), misses (2), live segments (3) and cached
segments (15).

**Instrumentation mode.** The per-byte copy/view counters (keys 4–9, 17–19) touch one shared
cache line on every operation, so they are off by default. Turn them on with
`enableHttpStats(true)` or `SALIVO_HTTP_STATS=1`; the tests and benchmarks that verify the
zero-copy claims do. Object, segment, request and pool counters are always kept, because limits
and leak checks depend on them.

**Counters (`httpStat(key)`).**

| Keys | Counters |
|---|---|
| 0–3 | segment allocations, pool hits, pool misses, live segments |
| 4–7 | parse, header, body and serialization copy bytes |
| 8 | bytes delivered as views |
| 9 | bytes written without a copy |
| 10–11 | live connections, live exchanges |
| 12–14 | HTTP/2 streams opened, resets, requests parsed |
| 15 | cached segments |
| 16 | timeouts fired |
| 17 | peak control-queue bytes |
| 18 | head relocations |
| 19 | HTTP/2 frames |


## 6. Ownership

| Resource | Owner |
|---|---|
| TCP socket | the connection (from `httpServer`/`httpClient` on; closed when the connection is closed or destroyed) |
| Receive segment, parser, control queue, write scratch | the connection |
| HTTP/1.1 exchange in progress | the application handle, plus the connection's `cur` reference |
| HTTP/2 open stream | the application handle, plus one stream-table reference; queued streams also hold an accept-queue reference |
| HTTP/2 reader task | the runtime (detached); holds one connection reference until it exits |
| Deadline timers | the stack frame of the operation, disarmed before the frame returns |

An exchange names its connection by **handle** and holds no reference to it, so there is no
ownership cycle. After `httpClose`, operations on the connection's exchanges fail with `Closed`.
Connections and exchanges are 36.1 generation-checked handles, so a stale handle fails with
`InvalidHandle`, and `runtimeDestroy` counts any that were never closed as leaks.

## 7. Limits (all configurable; defaults are conservative)

`setLimit(conn, key, value)` sets a limit on one connection. Deadlines, body/chunk limits, the
drain limit and the reset budget can change at any time and apply from the next operation. Keys
that size connection buffers or are advertised in SETTINGS (header count/bytes, frame size,
header list, streams, windows, control queue) are fixed once the HTTP/2 engine has started
(`InvalidArgument`). `setDefaultLimit(key, value)` sets
the default for connections created afterwards.

| Key | Default | Key | Default |
|---|---|---|---|
| `limitRequestLine` | 8 KiB | `limitStreams` | 100 concurrent streams |
| `limitHeaderCount` | 100 fields | `limitStreamWindow` | 65,535 |
| `limitHeaderBytes` | 32 KiB head / header block | `limitConnWindow` | 1 MiB |
| `limitFieldSize` | 8 KiB | `limitControlQueue` | 16 KiB |
| `limitBodySize` | 8 MiB (in either direction) | `limitDrain` | 64 KiB |
| `limitChunkSize` | 8 MiB | `limitPeerResets` | 1000 per connection |
| `limitFrameSize` | 16 KiB (advertised) | `limitConnections` | 10,000 (process-wide) |
| `limitHeaderList` | 32 KiB | | |

Exceeding a limit always fails the same way:

- **HTTP/1.1:** 413 for a body, 414 for the request line, 431 for headers.
- **HTTP/2:** a frame over the size limit is a FRAME_SIZE_ERROR; too many streams gets
  REFUSED_STREAM; oversized headers get ENHANCE_YOUR_CALM.
- **Connections:** `Refused` when the process-wide limit is reached.

Every queue is bounded: HTTP/2 inbound data by the stream windows, control frames by the control
queue, accepted streams by the stream limit. HTTP/1.1 writes go straight to the socket, and
HTTP/2 writes go straight to the socket once the flow-control window allows.

## 8. Timeouts and cancellation

| Timeout (ms) | Default | Applies to |
|---|---|---|
| `timeoutHeader` | 10,000 | from the first byte of a request head to its end |
| `timeoutIdle` | 60,000 | a keep-alive connection waiting for its next request; an HTTP/2 connection with no streams |
| `timeoutRead` / `timeoutWrite` | 30,000 | each socket read / write |
| `timeoutRequest` | 60,000 | the whole HTTP/1.1 request body |
| `timeoutStream` | 60,000 | each HTTP/2 wait (response head, DATA, window, stream slot, PING) |

**Timer mechanics.** Deadlines use the 36.1 timer heap. There is no thread per timeout.

- **Socket deadlines.** A deadline on a socket operation is a timer callback that closes the
  socket. That aborts the pending I/O in the kernel, and the operation returns `Timeout`.
  The timer lives in the waiting frame and is disarmed under the timer lock before the frame
  returns.
- **Stream deadlines.** HTTP/2 stream waits use a timer waiter, the same way as 36.1 `timeout`.

**Slowloris.** One byte every 100 ms against a 300 ms header deadline is closed after about
400 ms, with no response (test).

**Cancellation.** It follows 36.1 rules. A task cancelled inside an HTTP operation gets
`Cancelled`:

- **HTTP/1.1.** The connection closes, because its message state is unknown.
- **HTTP/2.** Freeing the exchange resets the stream.
- **Control-frame writes.** They are shielded from the caller's cancellation, so a cancelled
  handler's RST_STREAM still reaches the peer.
- **What gets released.** Buffers are released by reference count; waiters, timers and
  reactor interest by the 36.1 wake rule; stream state by the stream table.

**Runtime shutdown in the middle of HTTP traffic.** The stress suite checks every run that this
is safe: no violations, no surviving threads, and no live HTTP objects after `runtimeDestroy`.

A task cancelled before its first run never runs (36.1 rule). Hand a handle to a task with
`spawnOwning(entry, handle)` (new `rtaiospawnowning`): if that task never runs, the runtime closes or
releases the handle itself (stream, listener, file, channel, task, HTTP connection or exchange).
The stress suite accepts connections and hands out exchanges this way and requires
`runtimeDestroy` to find nothing left.

## 9. Security audit

| Threat | Defense | Test |
|---|---|---|
| Request smuggling | one framing interpretation, fail closed (§3) | framing cases in `http1_negative.sal` |
| Header / CRLF injection | inbound values without CR/LF/NUL; `addHeader` rejects them | negative tests |
| Integer / length overflow | 18-digit Content-Length; chunk size checked before shifting; HPACK integers ≤ 2²⁸; windows ≤ 2³¹−1 | overflow cases |
| Memory exhaustion | every limit in §7 checked before allocating; windows bound buffered DATA | lifecycle, stress |
| Slowloris | header, idle and read deadlines | `http1_negative.sal` |
| HPACK bombs | block, list and table limits checked before storing (§4) | HPACK negative cases |
| Flow-control abuse | windows enforced; small-frame coalescing; empty-DATA flood → ENHANCE_YOUR_CALM | flow tests |
| Stream exhaustion / rapid reset | stream limit; peer-reset budget (every RST_STREAM on a non-idle stream counts) | `rapid reset` case |
| Connection exhaustion | process-wide connection limit | — |
| Unbounded buffering | bounded control queue (a failed control write closes the connection); writes wait for the socket (backpressure) | lifecycle backpressure |
| Use-after-free / double free / stale views | reference-counted segments and objects; generation-checked handles; reset is idempotent; waiters fired only under their lock | all suites + leak cycles |

## 10. Platform support

The HTTP layer contains no platform code. On Windows it is certified with the IOCP
transport. On Linux, the verification script builds the runtime with GCC 14 (`-Wall -Wextra -Werror`) and runs
`tests/stage36_2/native_smoke.c` in a Docker container: HTTP/1.1 keep-alive and chunked
upload, HTTP/2 with PING, 100 multiplexed streams, a 1 MiB download under flow control,
RST_STREAM and GOAWAY. It passes 3 times on the epoll reactor and once on the poll(2) reactor,
with no leaks. The full Salivo-level suite on Linux and macOS still runs through
`scripts/stage36_2.py` on those hosts (CI). Platforms
without a 36.1 backend get generated stubs that return `Unsupported`.

## 11. Performance

`benchmarks/stage36_2/bench_http.sal` measures client and server on one runtime over loopback,
on Windows with 16 logical CPUs. The certification report records each run.

| Benchmark | Result |
|---|---|
| HTTP/1.1 small GET, 50 keep-alive connections | ~150,000 requests/s, 82 µs CPU per request (client + server) |
| HTTP/1.1 connect + GET + close | ~12,000 connections/s |
| HTTP/1.1 1 MiB GET | ~600–800 MB/s |
| HTTP/1.1 small POST (512 B) | ~14,600 requests/s |
| HTTP/1.1 streaming POST, 16 MiB bodies | ~430–510 MB/s |
| HTTP/2 small GET, one connection, 100 concurrent streams | ~23,000–25,000 requests/s |
| HTTP/2 sequential request latency | ~54 µs |
| HTTP/2 1 MiB GET (default 64 KiB windows) | ~300 MB/s |
| Idle keep-alive connection (both ends plus parked server task) | ~43 KB |
| Receive-segment allocations after warm-up | ~0 per request (pool hits) |

What made the difference (all measured with this benchmark):

- **Head + body in one system call.** A fixed-length response holds its head back until the
  first body write (HTTP/1.1 in the connection's write buffer, HTTP/2 as the HEADERS frames)
  and sends both together when the body is small. HTTP/1.1 small GET went from ~112k to ~150k
  requests/s.
- **END_STREAM on the last DATA frame.** A fixed-length HTTP/2 body ends with its last DATA
  frame instead of an extra empty frame. With the change above, a small HTTP/2 response is one
  system call instead of three: multiplexed throughput went from ~11k to ~25k requests/s, and
  latency from ~90 µs to ~54 µs.
- **Gathered writes.** A large DATA frame's 9-byte header (plus any held-back HEADERS) and its
  payload, and an HTTP/1.1 chunk-size line and its data, leave in one `WSASend`/`sendmsg` with two
  buffers (`sa_aio_write2` in the 36.1 transport); the payload is still not copied. 1 MiB HTTP/2
  downloads went from ~185 to ~288 requests/s.
- **Counters off by default** (instrumentation mode) and a last-stream cache in the HTTP/2
  stream lookup.

**Throughput tuning.** The defaults are conservative about memory. For bulk HTTP/2 transfers,
`setDefaultLimit(limitStreamWindow(), 262144)` and `setDefaultLimit(limitFrameSize(), 65536)`
raised 1 MiB HTTP/2 downloads by about 50% in a measurement taken before gathered writes existed. The cost is a
worst-case buffered-data bound four times larger per connection.

## 12. Status

**Implemented (certified by the gates).** Everything described above: the HTTP/1.1 parser,
serializer, keep-alive, pipelining, chunked coding with trailers and the strict framing
contract; the HTTP/2 frame engine, streams, multiplexing, flow control, SETTINGS, RST_STREAM,
GOAWAY, PING and HPACK; zero-copy views, pooled buffers and copy counters; limits, timeouts,
cancellation and backpressure.

**Experimental.** Two parts are implemented but have little coverage beyond their tests:

- the `Expect: 100-continue` automatic reply
- interim 1xx responses sent by the server

**Unsupported (rejected explicitly).**

| Feature | Behavior |
|---|---|
| HTTP/1.1 `Upgrade` / 101 responses, including the h2c upgrade | `respond(101)` returns `InvalidArgument`; `Upgrade` headers are passed to the application, not acted on |
| Server push | never sent; received, it is a PROTOCOL_ERROR |
| Transfer codings other than `chunked` | 501 |
| Stream priorities | validated, then ignored |
| Outbound trailers | not supported |
| HTTP/1.0 request bodies with Transfer-Encoding | 400 |

**Deferred to 36.3.**

- routing, middleware, a server object with a connection-accept loop and graceful drain
- handler scheduling policy, request/response convenience types, connection pooling for
  clients
- TLS and ALPN (since 1.3.36: `STD_TLS.md`)

**Deferred to later stages.**

- HTTP/3 and QUIC
- HPACK dynamic-table encoding (compression ratio)
- a zero-copy `string` view type in the language, which would remove the promotion copy in
  header accessors

## 13. Known limitations

- **HTTP/1.1 task model.** One task drives an HTTP/1.1 connection. A concurrent `nextRequest`
  on the same connection returns `InvalidArgument`.
- **Advertised HTTP/2 sizes are fixed at start.** Window, frame, stream and header-list sizes
  go out in SETTINGS when the engine starts; changing them later would need a SETTINGS update.
- **Stream lookup is linear after the last-stream cache.** It is bounded by the concurrent-stream
  limit (`Limit:` note in the source).
- **HTTP/2 client connections without TLS need prior knowledge.** With `httpsConnect` the server chooses (ALPN).
- **Linux and macOS.** Linux is verified at the C level in Docker; the Salivo-level
  suites and macOS run through the script on those hosts.

