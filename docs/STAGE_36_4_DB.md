# Stage 36.4 — Unified Database Connection Pooling and Stage 3 Optimizer Passes

Verification: `python scripts/stage36_4.py` starts PostgreSQL 16 and MySQL 8.4 in Docker, runs the
programs in `tests/stage36_4/` against them and against SQLite, and writes
`STAGE_36_4_VERIFICATION_REPORT.json`.

## `salivo.std.db`

One API covers every driver. The connection URL selects the driver:

| URL | Driver |
| --- | --- |
| `postgres://user:pass@host:5432/db` | PostgreSQL wire protocol 3.0 (native, no libpq) |
| `mysql://user:pass@host:3306/db` | MySQL client protocol 10 (native, no libmysqlclient) |
| `sqlite:path`, `sqlite::memory:` | embedded SQLite |

```salivo
><salivo.std.collections::{Vec, vecNew, push};
><salivo.std.db::{DbPool, DbConn, DbRows, dbOpen, dbOpenError, poolOk, dbAcquire, dbQueryArgs, rowCount, cellText};

func firstName(DbPool pool, string id) -> string {
    let c = dbAcquire(pool);                 // checked out; returned to the pool when c goes out of scope
    let mut args = vecNew<string>();
    args = push<string>(args, id);
    let rows = dbQueryArgs(c, "SELECT name FROM users WHERE id = ?", args);
    return cellText(rows, 0, 0);             // rows are freed when they go out of scope
}

func main() -> int {
    let pool = dbOpen("postgres://app:secret@127.0.0.1:5432/app", 8, 3000);
    if (!poolOk(pool)) { outln(dbOpenError()); return 1; }
    outln(firstName(pool, "1"));
    return 0;
}
```

| Function | Meaning |
| --- | --- |
| `dbOpen(url, maxConns, timeoutMs)`, `poolOk`, `dbOpenError`, `dbClose` | Create a pool. It opens one connection at once to check the URL and credentials. |
| `dbAcquire(pool)`, `connOk`, `poolError` | Check out a connection. Waits up to the pool timeout, then fails with a timeout. |
| `dbQuery(conn, sql)`, `dbQueryArgs(conn, sql, args)` | Run one statement. `?` placeholders are bound in order. |
| `dbExec`, `dbExecArgs` | Run a statement and return the number of rows changed. |
| `rowsOk`, `rowCount`, `colCount`, `colName`, `cellText`, `cellIsNull`, `rowsAffected`, `lastInsertId` | Read a result set. |
| `dbBegin`, `dbCommit`, `dbRollback`, `dbInTxn` | Transactions. |
| `dbError(conn)` | The connection's last error message. |
| `poolStat(pool, key)`, `setIdleCheck(pool, ms)`, `dbDriver(pool)` | Pool statistics and health-check tuning. |
| `dbStream(conn, sql)`, `dbStreamArgs`, `dbStreamWith`, `dbNext(rows)` | Read a result one row at a time. `dbNext` returns 1 for a row (read it as row 0), 0 at the end, or a negative error. |
| `setConnectTimeout`, `setQueryTimeout`, `setIdleTimeout`, `setMaxLifetime` | Pool time limits in milliseconds. |
| `dbCancelNew`, `dbCancel(token)`, `dbAcquireWith(pool, token)`, `dbQueryWith(conn, sql, args, token)` | Cancellation tokens. |
| `dbCloseWait(pool, ms)` | Close the pool and wait for connections that are still checked out. |

Error codes: `-3` connection lost, `-4` timeout, `-7` invalid argument, `-8` connect failure, `-10`
invalid handle, `-12` pool closed, `-13` connection busy, `-14` cancelled, `-15` query timeout, `-18`
query error.

### Pool behaviour

- **Connections open lazily**, up to `maxConns`. A checkout waits until a connection is free or the
  timeout passes. A task that waits is suspended and uses no thread, so any number of tasks may wait
  for a small pool.
- **A connection idle longer than the idle-check interval (1 s by default) is pinged before reuse.**
  PostgreSQL gets `SELECT 1`, MySQL gets `COM_PING`. A dead connection is closed and replaced, which
  covers server restarts and killed backends.
- **Dropping a `DbConn` returns it to the pool.** If the connection is still inside a transaction,
  it is rolled back first, so the next borrower never sees half-done work. A broken connection is
  closed instead of being returned.
- **A pool is thread-safe.** Several OS threads can check out connections at the same time. A
  checked-out connection belongs to one thread.
- **A connection runs one statement at a time.** A second statement on the same connection at the
  same time returns `-13`. Dropping a connection waits for its running statement.
- **`dbClose` stops new checkouts at once.** Checkouts that are waiting fail with `-12`. Connections
  still checked out close when they are returned. `dbCloseWait(pool, ms)` also waits up to `ms` for
  them. It returns 0 when every connection came back. It returns `-4` when some are still out; their
  running statements are then cancelled, and their next statements fail with `-14`.
- **Inside a `salivo.std.runtime` async task, database calls run on the runtime's blocking pool.**
  The task suspends while it waits, so the worker thread keeps running other tasks. On ordinary
  threads the calls run inline and block.

### Row streams

`dbQuery` reads the whole result into memory. `dbStream` reads it one row at a time, so memory stays
at one row however large the result is:

```salivo
let rows = dbStream(c, "SELECT id, name FROM users");
while (dbNext(rows) == 1) {
    outln(cellText(rows, 0, 1));   // the current row is row 0
}
```

- **The driver reads from the server only when `dbNext` asks for a row.** TCP flow control then
  slows the server down to the reader's pace (backpressure).
- **The connection stays checked out while the stream is open.** Other statements on it return
  `-13` until the stream ends or is dropped.
- **Dropping a stream before its end stops the statement.** The rest of the result is read and
  discarded. If rows still arrive after 50 ms, the server gets a cancel request. Then the connection
  is ready for the next statement.
- **Returning the connection to the pool ends any open stream on it.** After that, `dbNext` returns 0.
- **A stream runs one statement.** SQLite rejects trailing statements. PostgreSQL fails the stream
  when a second statement returns rows.

### Timeouts and cancellation

| Limit | Default | Effect |
| --- | --- | --- |
| `setConnectTimeout(pool, ms)` | the pool timeout | Covers the TCP connect and the whole handshake. A server that accepts but never answers fails the checkout with `-8`. |
| `setQueryTimeout(pool, ms)` | off | Applies to each statement, and to each `dbNext` wait of a stream. When it passes, the server gets a cancel request and the statement fails with `-15`. The connection stays usable. |
| `setIdleTimeout(pool, ms)` | off | Closes connections that stayed idle this long. A background sweep runs every 250 ms, so no checkout is needed. |
| `setMaxLifetime(pool, ms)` | off | Closes connections older than this when they are idle, or when they are returned. |

The idle-check interval (`setIdleCheck`) is a different setting. It decides when a checkout pings a
connection before handing it out. It never closes a healthy connection.

A cancellation token (`dbCancelNew`) stops the checkout or statement it is passed to. Cancel it from
any thread or task with `dbCancel`. Within 50 ms:

- **A waiting checkout fails with `-14`.**
- **A running statement or stream is stopped on the server, then fails with `-14`.** The connection
  stays usable.
- **A token that is already cancelled stops every later statement it is passed to.**

How each server stops a statement:

| Server | Mechanism |
| --- | --- |
| PostgreSQL | `CancelRequest` with the backend key |
| MySQL | `KILL QUERY <thread id>` on a separate connection |
| SQLite | the progress handler interrupts the statement |

A statement that the server finished anyway still fails, because the caller asked it to stop. If the
server does not answer a cancel request within the connect timeout, the connection is closed.

### Parameters and injection safety

A `?` placeholder is replaced by a quoted literal built for the connected server:

- Single quotes are doubled.
- Backslashes are escaped only on MySQL, and only when `NO_BACKSLASH_ESCAPES` is off. The server
  reports that setting after every statement.
- On PostgreSQL, parameterised statements are refused when `standard_conforming_strings` is off.

Values may contain any byte except NUL. The tests round-trip quote and backslash payloads through all
three drivers.

### Authentication

| Server | Methods |
| --- | --- |
| PostgreSQL | SCRAM-SHA-256 (the server's signature is checked), MD5, cleartext |
| MySQL | `caching_sha2_password` fast path; full path over plain TCP by encrypting the password with the server's RSA key (OAEP); `mysql_native_password` |

### Limitations

- **Connections are plaintext unless the URL asks for TLS** (since 1.3.36: `dbEnableTls()` and `?sslmode=require`, see `STD_TLS.md`).
- **The options after `?` are checked since 1.3.36.** Before, they became part of the database name. An option that is not known is now an error.
- **Parameters are bound as literals, not with the servers' prepared-statement protocols.** Every
  value is sent as text.
- **`dbQuery` buffers the whole result.** Use `dbStream` for large results.
- **Name resolution (DNS) is not covered by the connect timeout.**
- **`std.db` needs the Stage 3 compiler.** The Rust pipeline doesn't support its string-returning
  intrinsics. This is the same restriction as `std.web`.

## Stage 3 optimizer passes

The pass order in `compiler/stage3/optimizer/optimizer_pipeline.sal` is:

1. **Constant folding.**
2. **Store-to-load forwarding.** A read of a binding that is stored exactly once, where the store
   dominates the read, becomes a copy of the stored value.
3. **Copy propagation, then constant folding again.**
4. **SCCP** (`sccp.sal`). A `cond_br` on a known constant becomes a `br`, and unreachable blocks are
   removed.
5. **GVN** (`gvn.sal`). A pure computation equal to one in a dominating block is reused. Reads of a
   parameter that is never reassigned count as one value.
6. **Block-local CSE, then copy propagation.**
7. **LICM** (`licm.sal`). Non-trapping integer operations, constants and reads of never-reassigned
   parameters move out of natural loops into the loop preheader. Instruction ids are then renumbered
   to keep ascending order.
8. **Dead-code elimination.**

The pass set is chosen with `SALIVO_OPT_PASSES=sccp,gvn,licm|none`. `SALIVO_OPT_STATS=1` prints what
each pass changed, and `SALIVO_DUMP_SSA=<function>` dumps a function's SSA at each stage.

All passes share one dominator tree (`computeDominators` in `optimizer_verifier.sal`). The SSA
dominance verifier checks every result.

The compiler also compiles itself with these passes, and the C2 == C3 fixed point still holds.

Every instruction a pass rebuilds takes private copies of its text fields (`optCopyText`). The
Rust-built bootstrap compiler frees a replaced instruction's strings, so shared text would dangle.

## Memory safety of the toolchain

`sf` and `spm` put themselves and every compiler they start into a Windows Job Object. The Job
Object caps each process's memory: 8 GB by default, set with `SALIVO_MEM_LIMIT_GB`, and 0 turns the
cap off. A runaway compiler then fails with an allocation error instead of exhausting system memory.

For reference, peak memory is:

| Compiler and job | Peak |
| --- | --- |
| Stage 3 compiling a typical program | about 30 MB |
| Stage 3 compiling the whole compiler (90k AST nodes) | about 0.5 GB |
| Rust-built bootstrap compiler (gen1), whose runtime has no string arena | about 3 GB |

`scripts/memcap.py <GB> <command>` runs any command under the same kind of cap and reports its peak.
