# What the standard library guarantees

Since 1.3.36.

Who frees what, what waits how, what happens without memory, and what a system cannot do. The pages of the single modules have the details.

## Cleanup

**Texts, lists, maps and structs** are freed by the compiler. There is nothing to call.

**These values free what they hold** when the last owner is gone (`Drop`). A copy is one more owner:

| Value | At its end |
| :--- | :--- |
| `DbConn` | goes back to its pool; an open transaction is rolled back first |
| `DbRows` | the result is freed, a stream that still runs is stopped |
| `DbCancel`, `Mongo`, `TlsConfig`, `ByteBlock`, `Tensor` | freed or closed |
| `Secret` | overwritten with zeros, then freed |
| `WebServer` | freed with its TLS settings. Call `shutdown` before: that ends the connections |
| `OwnedStream`, `OwnedListener`, `OwnedUdp`, `OwnedFile`, `OwnedChannel` | closed |
| `ScopedTask` | cancelled and released |

**These are only numbers for something that the system holds.** Nothing is closed when they go out of sight, so close them by hand:

| Opened with | Closed with | A second close |
| :--- | :--- | :--- |
| `std.fs` `open` | `close` | does nothing |
| `watchOpen`, `mmapOpen` | `watchClose`, `mmapClose` | -1 |
| `tempFile`, `tempDirNew` | `removeFile`, `rmdir` (the folder must be empty) | does nothing, or -1 |
| `std.process` `childStart`, `childStartArgv` | `childFree`, which stops a child that still runs | -1 |
| `std.net` `tcplisten`, `tcpaccept`, `tcpconnect` | `closelistener`, `shutdown` | does nothing |
| `std.runtime` `tcpListen`, `tcpConnect`, `fileOpen`, `channel` | `listenerClose`, `tcpClose`, `fileClose`, `freeChannel`, or one of the `Owned...` values | an error |
| `spawn` of `std.runtime` | `release`, or `scoped` | an error |
| `dbOpen` | `dbClose`, or `dbCloseWait` | -12 |
| `std.http` `httpConnect`, `request` | `httpClose`, `freeStream` | an error |
| `bufferNew` of `std.runtime` | `bufferFree` | **not allowed** |
| `std.mem` `allocate` | `deallocate` | **not allowed** |
| `std.sync` `mutex`, `rwlock` | `mutexDestroy`, `rwlockDestroy` | `false` |

- **A number is not used again for something else**, as far as the table says "an error", "does nothing" or -1. A late second close never hits another file or connection. Tests: `second_close`, `net_handles`, `child_handles`, `io_handles`.
- **`bufferFree` and `deallocate` take addresses.** A second call is a fault of the program, as in C.
- **`lock` of `std.sync` needs `unlock`.** The guard does not unlock by itself.
- **When a program stops with `panic`, nothing is cleaned up.** The system closes files, sockets and database connections. Temporary files stay. On Linux, a child goes on.

## Waiting

| Module | In a task of `std.runtime` | On an ordinary thread |
| :--- | :--- | :--- |
| `std.runtime`, `std.http`, `std.web`, `std.tls` | only the task waits; its thread runs other tasks | `NotInTask`, where a call needs a task |
| `std.db`, `std.mongo` | only the task waits: the call runs on the blocking pool | the thread waits |
| `std.fs`, `std.io`, `std.process`, `std.net`, `std.tlsnet`, `std.log` | **the thread waits, and no other task runs on it** | the thread waits |
| `sleep` of `std.time` and `std.thread`, `lock`, `join`, channels of `std.sync` | **the thread waits** | the thread waits |

- Inside a task, run what blocks with `blocking(f, arg)` of `std.runtime`. It has 4 threads (`SALIVO_AIO_BLOCKING_THREADS`).
- Small files are usually faster to read directly. Keep `blocking` for big files, network drives and programs that you start.
- `runtimeStat(rt, 16)` counts locks, sleeps and joins that blocked a thread of the runtime. `SALIVO_AIO_DETECT_BLOCKING=50` prints every task that held one for 50 ms.

## Without memory

- **Texts, lists, maps, sets, queues and tensors** stop the program with "out of memory" and exit code 1. They never go on with a wrong value.
- **These give an error instead:** `allocate` (0), `bufferNew`, the cryptography modules and `std.tls`.
- **`tryReserve(v, n)` of `std.collections`** makes room for `n` more elements, or gives `false` and leaves `v` as it was. Ask it when the number came from outside:

```salivo
module main;
><salivo.std.collections::{Vec, vecNew, push, tryReserve};

func main() -> int {
    let mut rows = vecNew<int>();
    let wanted = 4000000000000000;
    if (!tryReserve<int>(rows, wanted)) { outln("too many rows"); return 0; }
    rows = push<int>(rows, 1);
    return 0;
}
```

- Linux grants memory that it does not have. When it runs out later, the system ends a program without asking it. `memCapSelf` sets a limit before that on Windows; on Linux use `ulimit -v` or a cgroup.

## What a system cannot do

| Module | Linux | macOS | Windows | Browser (`wasm32`) |
| :--- | :--- | :--- | :--- | :--- |
| texts, lists, math, `json`, `csv`, `regex`, `datetime` texts | yes | yes | yes | yes, but `:upper` and `:lower` |
| `fs`, `io`, `process`, `net`, `time`, `thread`, `sync`, `random` | yes | yes | yes | no |
| `runtime`, `http`, `web` | yes | yes | yes | no |
| `db`, `mongo` | yes | yes | yes | no |
| `secret`, `cipher`, `kdf`, `keys`, `pem` | yes | yes | yes | no |
| `tls` for clients | 1.2 and 1.3, needs OpenSSL 3 | 1.2 only | 1.2; 1.3 from Windows 11 and Server 2022 on | no |
| `tls` for servers, client certificates | yes | no | yes, see `STD_TLS.md` | no |
| `sys` | processes, memory, terminal, services of Salivo OS | processes, memory, disk, network | all but terminal and mounts | no |
| `cpu` | yes | all `false` | no AVX-512 | no |
| `desktop`, `game`, `audio` | see `STAGE_38_1_DESKTOP.md`; no `audio` | no | yes | no |
| `browser`, `ui` | no | no | no | yes |

Where a system cannot do something, the call says so: `Unsupported`, -12 or `false`. It never does something else instead.

**Small differences:**
- `chmod` on Windows changes only whether the file can be written. `copyFile` copies the permission bits on Linux and macOS.
- `symlink` on Windows may need the developer mode.
- `creationtime` of a file is its creation on Windows, and the last change of its metadata elsewhere.
- An environment variable set to `""` is removed on Windows, and is empty elsewhere.
- `childKill` ends the child, not what the child started, on Linux.
- Waiting times on Windows are exact to about 16 ms.

## Errors

Every error is one of these. None is thrown.
- **`Result<T, E>`**, with `?` to pass it on. New functions use it, with a kind for the program and a sentence for a person.
- **-1, `""`, `false` or 0** in older functions. The comment of each function says which.
- **`panic`** only for a fault of the program (an index outside a list) and for missing memory.

**One type for all modules: `Error` of `salivo.std.error`.** It has a `kind` to decide by, the `area` it comes from (`"fs"`, `"db"`), a `name` when the area knows more than the kind, and a `message`. `errorLine` makes one line of it.

**Functions whose names end in `Try`** do the same as the one without, and say why they failed:

| Module | Functions |
| :--- | :--- |
| `std.fs` | `openTry`, `copyFileTry`, `removeFileTry`, `renameTry`, `mkdirTry`, `rmdirTry`, `tempFileTry`, `tempDirNewTry`, `chmodTry`, `symlinkTry`, `readLinkTry`, `watchOpenTry`, `mmapOpenTry` |
| `std.process` | `childStartTry`, `childStartArgvTry`, `envSetTry` |
| `std.db` | `dbOpenTry`, `dbAcquireTry`, `dbQueryTry`, `dbQueryArgsTry`, `dbExecTry`, `dbExecArgsTry`, `dbBeginTry`, `dbCommitTry`, `dbRollbackTry` |
| `std.mongo` | `mongoConnectTry`, `mongoCommandTry` |

**The error types of the modules** (`IoError`, `NetworkError`, `AioError`, `HttpError`, `WebError`, `JwtError`, `CryptoError`, `TlsError`) and texts become an `Error` too. In a function that returns `Result<_, Error>`, `?` does it: `readStr(path)?`. Elsewhere call `toError()` and import `ToError`. A type of your own needs an `impl ToError for MyError`.

```salivo
module main;
><salivo.std.core::{Result, ok};
><salivo.std.error::{Error, ErrorKind, errorLine};
><salivo.std.fs::{copyFileTry, mkdirTry, rmdirTry};
><salivo.std.io::{readStr};

func backup(from: string, folder: string) -> Result<int, Error> {
    let _ = mkdirTry(folder)?;
    let _ = copyFileTry(from, folder + "/copy")?;
    let text = readStr(from)?;
    return ok<int, Error>(len(text));
}

func main() -> int {
    let r = backup("no such file", "backup_folder");
    if (!r.is_ok && r.error.kind == ErrorKind::NotFound) { outln(errorLine(r.error)); }
    let _ = rmdirTry("backup_folder");
    return 0;
}
```
On Linux it prints `fs: NotFound: No such file or directory: no such file to backup_folder/copy`. The sentence comes from the system, so decide by `kind` and never by the text.

**std has room for** 64 children, 64 watches and 256 mapped files at a time. One more is `ErrorKind::Full`; free one and try again.

**Names beside `ErrorKind::Other`:** `NotEmpty` (a folder that is not empty), `InUse` and `OtherDevice` in `fs`; `Busy` and `Query` (the server refused the statement) in `db`.
