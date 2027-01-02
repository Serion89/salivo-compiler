# Stage 36.1 — Multi-threaded Async I/O Runtime

Stage 36.1 adds `salivo.std.runtime`. It is a multi-threaded runtime that runs many
I/O-bound Salivo tasks on a small pool of worker threads.

This document covers what exists, how it works, and what it guarantees. The file
`STAGE_36_1_VERIFICATION_REPORT.json` records the current certification result and the
measured numbers. `python scripts/stage36_1.py` regenerates that report.

## 1. Architecture

```
Salivo program ──> salivo.std.runtime  (std/runtime.sal: typed handles, Result<_, AioError>)
                          │  rtaio* intrinsics, declared once in salivo_aio_abi.def
                          ▼
              salivo_aio_runtime.c  ── portable core ──────────────────────────────
              │ scheduler: N workers, per-worker queues, global queue, stealing
              │ tasks (fibers), waiters, timers (min-heap), channels, blocking pool
              │ handle table (generation-checked), lifecycle, statistics
              ├── salivo_aio_sys_win32.inc   locks, threads, clock, fibers, TLS
              └── salivo_aio_io_win32.inc    IOCP reactor, TCP, UDP, files
                          ▼
                 Windows: I/O completion port, overlapped sockets and files
```

| File | Role |
|---|---|
| `crates/salivo_backend/src/salivo_aio_abi.def` | The only definition of the runtime ABI. It covers every intrinsic, C symbol, signature, and blocking/thread-safety/ownership contract. |
| `crates/salivo_backend/src/salivo_aio_runtime.c` | Portable core. |
| `crates/salivo_backend/src/salivo_aio_sys_win32.inc` | Windows system primitives. |
| `crates/salivo_backend/src/salivo_aio_io_win32.inc` | Windows reactor and I/O. |
| `crates/salivo_backend/src/salivo_aio_unsupported.inc` | Generated from the ABI. Every call on other platforms returns `Unsupported`. |
| `crates/salivo_common/src/aio_abi.rs` | Reads the `.def` file for the host compiler (analyzer and backend). |
| `compiler/stage3/semantic.sal` (`aioIntrinsic`) | Reads the same `.def` file for the self-hosted compiler. |
| `std/runtime.sal` | Public API. |

The compiler has no per-function cases for the runtime. An `rtaio*` call is declared from the ABI
table and lowered as an ordinary external call, in both the host and the self-hosted compiler.

## 2. Execution model

**Tasks are stackful coroutines (fibers).** `spawn(f, arg)` creates a task that runs
`f(arg) -> int` on its own fiber stack (256 KiB reserved, committed on demand).

Sometimes a task must wait: for a socket, a file, a timer, a channel, another task, or a
blocking-pool job. When it does, it registers a waiter and switches back to its worker's
scheduler fiber. That worker immediately runs another task. When the wait source fires, the task
becomes runnable again and resumes on whichever worker picks it up.

No step in this path blocks a worker thread, sleeps it, or busy-polls. Because suspension is a
fiber switch, `await` needs no compiler state-machine transformation, and Stage 35.4 code runs
unchanged inside tasks.

**Workers.** `runtimeCreate(n)` makes `n` workers (0 means one per logical CPU). Each worker has:
- a local FIFO run queue behind its own lock
- the global injection queue, which receives tasks woken by the reactor, by other threads, or by `yield`
- work stealing: an idle worker takes half of a random victim's local queue

There is no single runtime-wide lock on the hot path. Idle workers sleep on a condition variable.
A SEQ_CST handshake between the runnable counter and the idle counter guarantees that a newly
queued task always wakes a sleeper. Measured idle CPU over one second with 16 workers is ~0 µs
(`tests/stage36_1/idle.sal`).

**Fairness.** Scheduling is cooperative with bounded starvation:
- Every 31st pick a worker checks the global queue first.
- `yieldNow()` puts the task at the tail of the global queue.
- A task that completes 128 ready operations in a row (channel sends/receives that did not need to wait) is forced to yield.
- **Preemption.** In every file that imports `salivo.std.runtime` (or uses `async`), the compiler
  inserts a safepoint (`rtaiosafepoint()`) at the top of each `while`/`for` body. A per-runtime
  monitor thread (sysmon) asks a task that has held its worker longer than the time slice
  (`SALIVO_AIO_TIMESLICE_MS`, default 10 ms, 0 disables) to yield at its next safepoint. A CPU-bound
  loop therefore cannot starve other tasks, even on a single worker (`tests/stage36_1/async_await.sal`).
  A long-running C call cannot be preempted; the blocking detector reports it.

**Reactor.** A single reactor thread per runtime owns the timer heap and the OS event source:
- **Windows:** an I/O completion port (`GetQueuedCompletionStatusEx`); sockets and files use overlapped I/O.
- **Linux:** edge-triggered epoll; sockets are non-blocking and a readiness sequence per socket prevents lost wakeups. `SALIVO_AIO_POLL=1` selects the poll reactor instead.
- **macOS/BSD:** `poll(2)` over the sockets that currently have waiters.

On POSIX, fibers are `ucontext` contexts on `mmap`'d stacks with a guard page, and regular-file
reads and writes run on the blocking pool (regular files are not pollable).

While a runtime exists, it requests 1 ms system timer resolution (as the Go runtime does). The
cost is higher power use while running; the resolution is released at destroy. Without this,
timers wake up to 15.6 ms late.

## 3. Task lifecycle

```
Created ─spawn─> Runnable ─pick─> Running ─wait─> Waiting ─wake─> Runnable ...
                                     │
                                     ├─ returns ──────────────> Completed
                                     ├─ returns after failTask() ─> Failed
                                     └─ returns after observing cancellation ─> Cancelled
Created/Runnable ─cancelled before first run─> Cancelled (body never runs)
```

An atomic scheduling word guards every transition: `IDLE → QUEUED → RUNNING → (NOTIFIED)`, and `DONE` is terminal.
- **Only one party can queue a task.** Queuing requires the transition `IDLE → QUEUED`. A task therefore sits in at most one queue, and duplicate wakes are no-ops.
- **One worker at a time.** A dequeued task must be `QUEUED` to become `RUNNING`. A second guard (`running_on`) proves no two workers ever execute the same task. Violations are counted (`runtimeStat(rt, 13)`), and every test requires the count to be 0.
- **No lost wake-ups.** A wake that arrives while the task is still switching out sets `NOTIFIED`. The scheduler sees it after the switch completes and re-queues the task.
- **Terminal is final.** A finished task is `DONE`, so it can never be queued again.

## 4. Error model

Every fallible call returns `Result<_, AioError>`:

| AioError | Meaning |
|---|---|
| `WouldBlock` | Non-waiting operation found nothing (`tryRecv`). |
| `Eof` | Stream or file ended (peer closed its side). |
| `ConnectionReset` | Peer reset or aborted the connection. |
| `Timeout` | `timeout()` expired. |
| `Cancelled` | The calling task was cancelled, or the awaited task finished cancelled. |
| `Closed` | Channel closed, or a socket/file closed by another task while in use. |
| `InvalidArgument` | Bad argument or invalid state (negative timeout, cancelling a finished task, reading from a task handle, ...). |
| `Os` | Any other OS error; `lastOsError()` returns the OS code. |
| `Shutdown` | The runtime is shutting down, joined, or destroyed. |
| `InvalidHandle` | Stale, released, closed, or unknown handle. |
| `Full` | `trySend` on a full bounded channel. |
| `Unsupported` | No backend for this platform. |
| `NotInTask` | Task-only call made outside a task. |
| `ConnectionRefused`, `AddressInUse` | As named. |
| `Truncated` | A datagram was larger than the receive buffer. |
| `TaskFailed` | The awaited task called `failTask(code)`. |

## 5. API summary (`salivo.std.runtime`)

- **Lifecycle:** `runtimeCreate`, `runtimeStart`, `runtimeRun`, `runtimeShutdown`, `runtimeJoin`, `runtimeDestroy`, `runtimeStat`.
- **Tasks:** `spawn`, `awaitTask` (await, keep the handle), `join` (await and release), `timeout`, `release`, `cancel`, `isCancelled`, `taskIsCancelled`, `taskState`, `yieldNow`, `currentTask`, `failTask`, `workerId`.
- **Timers:** `sleep`, `delay`, `timeout`, `nowMicros`.
- **Blocking work:** `blocking(f, arg)` runs `f` on the bounded blocking pool.
- **Channels:** `channel(capacity)`, `send`, `trySend`, `recv`, `tryRecv`, `closeChannel`, `channelLen`, `freeChannel`.
- **TCP:** `tcpListen`, `listenerPort`, `tcpAccept`, `listenerClose`, `tcpConnect`, `tcpRead`, `tcpReadExact`, `tcpWrite`, `tcpWriteText`, `tcpShutdown`, `tcpClose`, `streamPort`.
- **UDP:** `udpBind`, `udpPort`, `udpSendTo`, `udpRecvFrom` (returns a `Datagram`), `udpClose`.
- **Files:** `fileOpen` (with `modeRead()`, `modeCreate()`, `modeAppend()`, `modeReadWrite()`), `fileRead`, `fileWrite`, `fileWriteText`, `fileSeek`, `fileFlush`, `fileClose`.
- **Buffers:** `bufferNew`, `bufferFree`, `bufferGet`, `bufferSet`, `bufferPutText`, `bufferText`. Buffers are caller-owned and bounds-checked.

- **Runtimes:** up to 32 live at once. `spawnOn(rt, f, arg)` targets one explicitly;
  `runtimeUse(rt)` picks the runtime for handle-less calls from the current OS thread. Tasks always
  use their own runtime. Handles carry their runtime, and a destroyed runtime's handles never resolve.
- **Text channels:** `textChannel(capacity)`, `sendText`, `trySendText`, `recvText`, `tryRecvText`,
  `closeTextChannel`, `textChannelLen`, `freeTextChannel`; each message is an owned copy.
- **IPv6:** every host parameter accepts IPv4, IPv6 (`"::1"`, `"[::1]"`, `"::"`) or a name;
  IPv6 sockets are dual-stack. `Datagram.peerHost` is the sender's textual address.
- **Owning guards (RAII):** `ownStream`, `ownListener`, `ownUdp`, `ownFile`, `ownChannel` wrap a
  handle and close it when the guard goes out of scope; `scoped(task)` cancels and releases the task
  at scope exit. `streamOf`, `listenerOf`, `udpOf`, `fileOf`, `channelOf` and `taskOf` give a
  borrowed view for the calls above. This needs a compiler that runs `Drop` at scope exit: the
  Stage 3 compiler (sf's default code generator) does; the host Rust pipeline does not, and its
  resources are then reclaimed by `runtimeDestroy`.
- **Checked unwrapping:** `expectStream`, `expectListener`, `expectUdp` panic with the operation
  and the error name (`errorName`) instead of reading the value of a failed result.

### async / await

```salivo
async func fetch(id: int, label: string) -> int {
    let s = sleep(10);
    return id * 2;
}

func main_task(x: int) -> int {
    let t = fetch(1, "a");            // starts the task, returns a Task
    let r = await t;                  // Result<int, AioError>
    let v = await fetch(2, "b");      // start and wait
    return 0;
}
```

Tasks are stackful, so async needs no state machine. Both compilers apply the same
desugaring (`crates/salivo_frontend/src/desugar.rs`, `desugarAsync` in `compiler/stage3/main.sal`):
- `await e` becomes `asyncJoin(e)`: wait, release the task, return `Result<int, AioError>`.
- `async func f(params) -> int` is renamed in place to `fAsyncBody`. A generated `f(params) -> Task`
  wrapper copies the arguments into a runtime argument block and spawns the generated `fAsyncEntry`
  thunk, which unpacks them and calls the body. Parameters may be `int`, `bool` or `string`; the
  result is `int` (or nothing). Other signatures are compile errors.
- A failed spawn (for example during shutdown) yields a `Task` whose `await` reports that error.

The compiler type-checks await. `join(42)` is rejected by both compilers: the host compiler reports
"expected Task, found int", and C2 reports `SEM022`.

## 6. I/O semantics

**TCP** is completion-based overlapped I/O:
- Connect uses `ConnectEx`, accept uses `AcceptEx`, and reads and writes use `WSARecv`/`WSASend`.
- `tcpRead(s, b, max)` returns 1..max bytes. It returns `Eof` when the peer closed its sending side. Partial reads are normal; `tcpReadExact` loops.
- `tcpWrite` writes all `len` bytes, continuing internally over partial completions. On error, the bytes already written are available through `rtaiolastvalue`.
- `tcpShutdown` half-closes the connection.
- `listenerClose` makes a pending `tcpAccept` return `Closed`.
- `TCP_NODELAY` is set on every stream.

**UDP** (IPv4) uses `WSASendTo`/`WSARecvFrom`:
- Several tasks may receive on one socket concurrently.
- A datagram larger than the buffer returns `Truncated`.
- ICMP port-unreachable reports are disabled, so an earlier send to a dead port cannot fail a later receive.
- Invalid hosts or ports return `InvalidArgument`.

**Files:**
- **Reads and writes** are native overlapped I/O through the completion port, at the handle's current position (append mode writes at end of file). `fileSeek` adjusts the position.
- **Open, flush and close** run on the blocking pool, because `CreateFileW`, `FlushFileBuffers` and `CloseHandle` can block inside the OS.
- **The blocking pool** has bounded capacity: 4 threads and a queue of 256 by default (`SALIVO_AIO_BLOCKING_THREADS`, `SALIVO_AIO_BLOCKING_QUEUE`). A submitter that finds the queue full is suspended until there is room (backpressure). A cancelled submitter whose job has not started yet is withdrawn. A job that is already running cannot be interrupted, so its real result is returned. `fileClose` is never withdrawn, so no OS handle leaks. The pool is drained and joined at `runtimeJoin`.
- **Positions:** one task at a time owns a file handle's position.

**Name resolution:** numeric IPv4 and `localhost` are resolved inline. Other names go through `getaddrinfo` on the blocking pool.

## 7. Timers

The reactor keeps one min-heap, ordered by deadline and then by arming order. It never creates a
thread per timer. Arming a timer earlier than the reactor's current wait interrupts that wait. A
cancelled or finished sleeper removes its node under the timer lock.

The tests cover:
- ordering: deadlines 40 ms apart are armed in reverse order and fire in deadline order
- 10,000 concurrent timers
- cancellation
- `timeout`
- negative durations
- shutdown with timers still pending

## 8. Channels and backpressure

A channel carries `int` values.
- **Bounded** (`capacity > 0`): never holds more than `capacity` values. A sender that finds it full parks, with its value kept in its own stack frame. No buffer memory is allocated for it. When a receiver makes room, it moves the oldest waiting sender's value into the channel and wakes that sender.
- **Unbounded** (`capacity 0`): grows as needed.
- **Close:** after `closeChannel`, buffered values can still be received, and then `recv` returns `Closed`. Waiting senders get `Closed`, which tells them their value was not delivered.
- **Cancellation:** a cancelled waiter unlinks itself under the channel lock. A sender is never both cancelled and delivered, so values are neither lost silently nor duplicated. The MPMC test checks exact sums.

## 9. Cancellation

`cancel(t)` sets the task's cancel flag and wakes it. Cancellation is cooperative. It takes effect
at the task's next suspension point, or when the task calls `isCancelled()`:
- **await, sleep, channel waits and blocking-pool waits** return `Cancelled`.
- **Socket and file I/O:** the task calls `CancelIoEx` on its own OVERLAPPED, then waits for the aborted completion. The kernel therefore never writes into a stack frame that has returned. An operation that completed despite the cancel returns its real result, so no data is lost.
- **Final state:** a task that observed its cancellation finishes `Cancelled`. A task that finished without reaching a cancellation point finishes `Completed`. A task cancelled before its first run never runs.
- **Cancelling a finished task** returns `InvalidArgument`.

**Races.** The stress suite (run 20 times per certification) exercises:
- cancel/wake races on timers
- cancelling tasks parked in socket reads
- cancelling file writers mid-stream
- shutdown with channel waiters, long timers, parked readers and a blocked accept

## 10. Memory ownership

| Object | Owner | Freed when |
|---|---|---|
| Runtime | the program (runtime handle) | `runtimeDestroy`, which checks that nothing leaked |
| Task | handle table (one ref) + "alive" (one ref) + an in-flight I/O completion (one ref while pending) | handle released **and** task finished **and** no completion pending |
| Fiber stack | worker fiber pool (≤ 64 per worker) | reused, or deleted on overflow or worker exit |
| Socket / file / channel | handle table ref + one ref per operation in progress | `close`/`freeChannel` drops the table ref; memory is freed after the last in-flight operation returns |
| I/O request (OVERLAPPED) | the issuing task's stack frame | the frame returns only after the completion arrived |
| Timer node, channel waiter, join waiter, pool job | the waiting frame | unlinked under its lock before the frame returns |
| Buffer | the program | `bufferFree` |

**Wake rule.** Every waker fires a waiter either while holding the lock that protects it (timers,
channels, joins, pool), or while holding a reference on the task (I/O completions). The waiting
side always re-acquires that lock, or waits for `done`, before its frame ends. So no runtime object
can wake a finished frame or a destroyed task.

**Stale handles.** Handles are `generation << 24 | slot`. Reusing a slot bumps its generation, so a
stale handle fails with `InvalidHandle` instead of reaching the new object (ABA protection). This
is tested by churning 200 tasks through the table before reusing an old handle.

**Stage 35.4 integration:**
- Salivo code inside tasks uses the unchanged Stage 35.4 allocator.
- Stage 3's size-class free lists are `thread_local`. The functions that touch them are now `noinline`, so a TLS address can never be reused after a fiber migrates to another thread.
- The C runtime's live-allocation counter is now atomic.
- Owning guards close their resources through `impl Drop`. Stage 3 now keeps a std type's
  `impl Drop for Type` whenever the program uses `Type`; before, it dropped every std `impl` block.
- Fatal-error exits (`panic`, failed assertions, out-of-bounds) flush and call `_Exit(1)`.
  `exit()` would run C runtime teardown while async worker threads still run, which crashed.

## 11. Thread-safety audit

| Shared object | Mutable state | Synchronization | Concurrent operations |
|---|---|---|---|
| Runtime registry | the one live runtime | `g_rt_lock` (create/destroy only) | any thread |
| Handle table | slots, generations, free list | reader/writer lock: lookups shared, insert/remove exclusive | lookups in parallel |
| Worker local queue | intrusive FIFO | per-worker lock; `qlen` atomic for lock-free emptiness checks | owner pushes/pops, stealers take half |
| Global queue | intrusive FIFO | own lock; `gq_len` atomic | any thread |
| Idle handshake | `nidle`, `runnable` | SEQ_CST atomics + idle lock/condvar | enqueuers vs sleeping workers |
| Task | state, sched word, cancel flag | atomics (ACQ_REL); joiner list under the task lock | one worker runs it; any thread wakes/cancels |
| Timer heap | heap array | `tm_lock` | tasks arm/disarm, reactor fires |
| Channel | ring buffer, waiter lists, closed | per-channel lock | any number of senders/receivers |
| Blocking pool | job queue, capacity waiters | pool lock + condvar | submitters vs pool threads |
| Socket / file | OS handle, closed flag | per-object reader/writer lock: issuing I/O shared, close exclusive, so `CancelIoEx`/I/O never target a closed and reused handle value | concurrent reads and writes on one socket; one positional user per file (a concurrent read/write/seek fails `InvalidArgument`) |
| Statistics | counters | relaxed atomics | read anywhere |

Lock order is always outermost first: object locks (channel, timer, task, tasks, pool), then queue
locks, then the idle lock. Workers holding the idle lock read the live-task count atomically instead
of locking.

**Shutdown behavior:** `runtimeShutdown` takes the tasks lock to cancel every live task. Each lock
above is released before `runtimeJoin` tears the structure down.

## 12. Shutdown

1. `runtimeShutdown(rt)` refuses new spawns and cancels every live task, including detached ones, which sit on the live-task list. Parked tasks wake and observe `Cancelled`. Pending I/O is cancelled with `CancelIoEx` and completes. Timers and channel waits unlink.
2. `runtimeJoin(rt, timeoutMs)` waits until no task is alive. On timeout it returns `Timeout` and can be called again. It then stops and joins the workers, drains and joins the blocking pool, stops and joins the reactor, and releases timer resolution. No runtime thread survives, which the tests check with `runtimeStat(rt, 17) == 0`.
3. `runtimeDestroy(rt)` counts every handle still live (unreleased finished tasks, and sockets, files and channels never closed) as a leak, then frees them. It also checks that no runtime-owned object, fiber, armed timer or queued job remains. If anything was leaked it returns `Os` (after reclaiming it); stat 23 reports the count.

The cycle is repeatable: `runtime_core.sal` runs three full create → run → shutdown → join → destroy cycles.

## 13. Observability

`runtimeStat(rt, key)` reads counters derived from live runtime state. Nothing is maintained separately for tests.

| key | value | key | value |
|---|---|---|---|
| 0 | workers | 13 | scheduler invariant violations |
| 1 | live tasks | 14 | live fibers |
| 2 | runnable tasks | 15 | max tasks running at once |
| 3 | waiting tasks | 16 | blocking operations detected on workers |
| 4 | pending I/O | 17 | runtime OS threads alive |
| 5 | armed timers | 18 | live buffers (any handle) |
| 6 | channel waiters | 20 / 21 / 22 | live channels / sockets / files |
| 7 / 8 | tasks created / destroyed | 23 | objects leaked at the last destroy |
| 9 | runtime-owned objects | 24 | timers fired |
| 10 | queued blocking jobs | 25 / 26 | process CPU µs / monotonic µs |
| 11 | steals | 27 / 28 | peak working set / private bytes |
| 12 | task switches | 100+i / 200+i | tasks run / busy µs of worker i |

**Blocking detector.**
- **Hook:** legacy blocking primitives report themselves when called on an async worker, and `runtimeStat(rt, 16)` counts them. The hooked primitives are `rtsleepms`, blocking channel receive, mutex lock, condvar wait and thread join.
- **Watchdog:** with `SALIVO_AIO_DETECT_BLOCKING=<ms>`, the reactor also reports any task that holds a worker for longer than `<ms>` without suspending, and prints a message. It is off by default.

## 14. Deferred to later stages

These are **not** part of 36.1:
- **36.2:** select/multi-wait over channels and I/O; channel payloads beyond `int` and `string`;
  `async func` parameters beyond `int`/`bool`/`string`.
- **36.3:** TLS (since 1.3.36: `STD_TLS.md`).
- **36.4:** HTTP server framework and connection pooling built on this runtime.

## 15. Known limitations

- Each platform is certified by running `scripts/stage36_1.py` on it. Windows and Linux are
  certified locally; macOS is certified by the CI macOS job.
- Preemption happens only at compiler-inserted safepoints; a long-running C call keeps its worker.
- Up to 32 live runtimes per process. One positional user per file handle.
- RAII guards need the Stage 3 compiler (see Section 5).
- Fiber stacks reserve 256 KiB (`SALIVO_AIO_STACK_KB`), so deep recursion inside a task can overflow.
- Parked tasks cost roughly 18 KiB of committed memory each (fiber stack pages + guard).
- Every closed TCP client connection holds an ephemeral port in TIME_WAIT for minutes (OS
  behavior). The certification script paces network-heavy programs to stay inside the OS range.

## 16. Certification

`python scripts/stage36_1.py` runs the whole process:
1. It rebuilds C0 → C1 → C2 → C3 and requires C2 = C3.
2. It compiles every test, example and benchmark **with C2 only**. There is no fallback to the host compiler, and each artifact records the compiler generation and hash.
3. It runs everything, repeats the race-sensitive suites, and checks the ABI against the C sources and the committed `STAGE_36_1_ABI_MANIFEST.json`, including two tamper tests.
4. It builds the release bundle twice under `SOURCE_DATE_EPOCH` and requires the two to be byte-identical. It re-reads the archive, checking members, hashes, manifests and the bundled C2.
5. It writes `STAGE_36_1_VERIFICATION_REPORT.json`. The verdict is green only when every mandatory gate passed.
