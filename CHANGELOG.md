# Changelog

## 1.3.36

### Added: standard library
- **Encryption:** `salivo.std.cipher` has AES-GCM and ChaCha20-Poly1305. `sealText` and `openText` do the common case in one call.
- **Passwords and keys:** `salivo.std.kdf` has Argon2id (`hashPassword`, `verifyPassword`), HMAC, HKDF and PBKDF2.
- **Signatures and key exchange:** `salivo.std.keys` has Ed25519, ECDSA and ECDH on P-256, and X25519.
- **Key files and certificates:** `salivo.std.pem` reads and writes private and public keys in PEM and DER, and reads X.509 certificates.
- **`salivo.std.secret`:** a `Secret` holds bytes that are set to zero before their memory is given back.
- **`salivo.std.digest`:** SHA-384 and SHA-512 of memory and lists.
- **`parseIpv4` in `salivo.std.net`:** an error for a text that is no IPv4 address.
- **TLS for clients:** `salivo.std.tls` encrypts the streams of `salivo.std.runtime`, `salivo.std.tlsnet` the blocking sockets of `salivo.std.net`. The chain, the dates and the host name of a certificate are always checked. The protocol is the system's: OpenSSL 3 on Linux, SChannel on Windows, Secure Transport on macOS (TLS 1.2 only).
- **TLS for servers:** `useTls` turns a server of `salivo.std.web` into one for HTTPS (HTTP/2 and HTTP/1.1), also for a new certificate while it runs. `tlsServer` and `tlsNetServer` do it for any stream, `tlsRequireClientCert` asks for certificates of clients. Linux and Windows, not macOS.
- **One error type:** `Error` of `salivo.std.error` says what kind of failure it was, where, and why. 27 new functions of `fs`, `process`, `db` and `mongo` give it (`copyFileTry`, `dbQueryTry`, ...), and `?` turns the errors of the other modules into it.
- **`tryReserve` in `salivo.std.collections`:** makes room in a list, or says that there is no memory for it.
- **What std guarantees** is written down in `docs/STD_GUARANTEES.md`: cleanup, waiting, missing memory, limits of each system. `VERSIONING.md` says how a function of std is deprecated.
- **TLS for databases:** after `dbEnableTls()` of `salivo.std.dbtls`, `?sslmode=require` encrypts PostgreSQL and MySQL, and `?tls=true` MongoDB. The certificate is always checked in full.
- **HTTPS:** `httpsConnect` in `salivo.std.http`, with HTTP/2 or HTTP/1.1, whichever the server prefers.

`docs/STD_CRYPTO.md` and `docs/STD_TLS.md` have examples and limits.

### Added: windows
- **`windowCreateLight` in `salivo.std.desktop`:** a 2D window for ordinary programs, drawn by the processor without OpenGL. It needs a few megabytes instead of tens, has smooth text, and redraws while the user drags an edge.
- **Windows on a Linux desktop:** 2D windows over X11, on Wayland through XWayland, without a library. Limits: `docs/STAGE_38_1_DESKTOP.md`.
- **Windows: a window shows the icon of its program** (icon 1 of the `.exe`).

### Added: language
- **`?` converts errors:** in a function that returns `Result<T, E>`, `expr?` on a result with another error type calls the `toError()` of that error, when the method returns an `E`. Before, this was the error SEM088.

### Changed
- **`procPrivate` in `salivo.std.sys` on Linux** no longer counts shared memory, so its numbers are smaller than before.

### Deprecated
- **`sha256()`, `sha512()`, `blake3()`, `aes128()` and `aes256()` of `salivo.std.crypto`** only fill a struct: they never hashed or encrypted anything. Use `sha256Hex`, `salivo.std.digest` and `salivo.std.cipher`. They go on working as before and are removed in 2.0 at the earliest.

### Fixed
- **Options in a database URL became part of the database name**, also `?sslmode=require`. They are checked now, and an unknown one is an error.
- **A member of an enum without payloads was accepted** (`p.error.message` with the `WebError` of `salivo.std.web`), and the program crashed or failed late with BE006. It is now an error (SEM078).
- **`secSeed` gave a seed made of old memory when the random source of the system failed.** It is now an error.
- **`symlink` on Windows said it had made a link** that it had not made, for example when the name was taken. It now gives -1.
- **`parseip` read malformed texts as an address** (`"1.2.3"` as 1.2.3.3, `"server7"` as 0.0.0.7). It now gives 0.0.0.0.
- **`resolve` gave a wrong IPv4 address for a name that only has an IPv6 address.** It is now an error that names the address.
- **`tcpconnecthost` in `salivo.std.net` accepted only IPv4 addresses.** A name now works too.
- **A server of `salivo.std.web` that had ended kept its locks and counters**, about 2 KB each time.
- **A variable called like an imported module of std had no methods:** `io.show()` was an error (SEM003).
- **A method called like a function of std** (`abs`, `rename`) could not be called in a program that also used that function (SEM003).
- **A std type's own version of a trait never reached the program** (`impl Display for String`), so calling its method was an error (SEM003).

## 1.3.35

### Fixed
- **The database pool locked up when more tasks waited for a connection than the runtime has blocking threads** (4 by default). A waiting task is now suspended and uses no thread. A task that is cancelled while it returns a connection no longer loses that connection.
- **Memory corruption in web handlers:** a blocking job (`rtaioblocking`) that stored a new struct or string in its argument gave wrong answers and crashed the server. The job now works in the heap of the request that waits for it.
- **A panic in a web handler ended the whole server.** It now ends that request with status 500. Its memory is freed and its database connections go back to the pool. See `docs/STAGE_36_3_WEB.md`, section 11, for what is not cleaned up.
- **Changes to a global struct or to a struct inside another struct were lost** when a function made them (`bump(g)`, `bump(o.part)`). The function now gets the struct itself, as it does for a local variable. It still gets a copy when it may replace the struct while it works on it, or when it returns such a struct.
- **`memforget` ran `drop` anyway.**
- **A program function with the name of a built-in one (`find`, `replace`, ...) broke the standard library's own calls.**
- **A string was never freed when its address (`rtstrtoptr`) was passed to a function that only reads it.** When the address is stored in a struct, the string is still kept for ever.
- **Windows: a server could stop accepting connections** after clients had reset theirs.
- **`rtaiobufstr` could crash for an address at the start of a mapped file.** It returns `""` for every address that does not come from `rtaiobufnew`.
- **A generic type with an `impl` never freed what it held** (`struct Hold<T> { v: T }` with `impl Hold`): one block per text, list or struct. Each set of type arguments now has its own methods. Such a method is checked for every type it is used with, so `let s: string = self.v;` is refused when the program also uses `Hold<int>`.
- **A generic struct named with and without its type arguments gave wrong values:** with `func f(h: Hold) -> int { return h.n; }`, `f(Hold<string> { ... })` returned 0. Missing type arguments are now worked out (`Hold { v: 5 }` is a `Hold<int>`). Where a type is written without them (`h: Hold`), all its values have one common form: they are read correctly, but texts, lists and structs in fields of the type parameter are not freed. Write `Hold<string>` to avoid that.
- **A value with its own `Drop`, taken out of an `Option` in a loop, could crash the program** when the `Option` came from the caller and was set again later in the loop.
- **Windows: `tcplisten` opened a port that another listener was already using.** It now returns an error.
- **`:int` and `:float` on a `bool` field or list element crashed the program.** They are now refused (SEM083), as for a `bool` variable.

### Fixed: security
- **PostgreSQL:** after a program ran `SET standard_conforming_strings = off`, parameters were still quoted the old way, and a value could end its own quotes.
- **Web tokens:** a line feed inside a role or an audience made two of it. A token with the role `"guest\nadmin"` passed `requireRole("admin")`.
- **`spm install` and `spm build` accepted a package by name and version alone** when it was already in `packages/` or in a folder beside the project. Content that differs from the lock file is now refused. A cached package with a broken manifest no longer counts as valid.

### Fixed: memory and ownership
- **Programs that read freed memory are fixed or refused:** `use(push(v, x)); use(v);`, `let b = a; drop(b); veclen(a)`, `drop(v); veclen(v)`, a struct read after `set`, `put`, `remove` or `clear` had ended its entry in a container, and a value stored in a struct in a loop with `break` or `continue`.
- **Dropping one field (`drop(q.v)`) or the value of an `Option`** in a branch or a loop could free it twice or never.
- **Leaks closed:** `push` on the result of a function that returns one of its arguments, a global list, queue or map that is updated by a function which changes another global, `set(w, i, get(v, i))`, `sortBy` on structs with texts, results that are ignored, and values held in `Box` and `Arc`.
- **`LOG.lines = push(LOG.lines, line(i))` lost the new element** when `line` changed another global. Such a push also copied the whole list: 100,000 pushes took a minute and now take 0.1 seconds.
- **Threads:** each thread that ended kept its heap, and texts made by one thread and freed by another were never used again. Memory grew without end in both cases.
- **Out of memory in a list, map, set, queue or `String`** crashed. It is now the panic `out of memory`.

### Fixed: compiler
- **A parameter, loop variable or `match` name with the name of a constant meant the constant.** With `std.math` imported, `func f(E: float)` computed with 2.718.
- **Own functions named `print`, `println` or `out`** got their argument turned into a text, and an own `init` did not link.
- **Correct programs that were refused now compile:** a generic function over a generic struct when something else has the name of the function; an enum value beside an argument with a comparison, `!x`, a shift or a call of a built-in function; two modules with a private struct of the same name; an own function `iter`; `b.value + "!"` on a `Box`; `tryGet` on an enum; packages that use a package that uses a third one; and a comment that contains `/*` above the imports.
- **Wrong programs that were accepted are now errors:** a missing comma between struct fields (the second field was lost) and `~` on a float.
- **Large programs compile faster.** 1,000 variables that own something in one function took 47 seconds and now take 0.3; a chain of 2,000 `else if` took 30 seconds and now takes 1; a text literal of 1.6 MB took 38 seconds and now takes 1.
- **Kiln:** `SALIVO_KILN_OPT=0` failed for every program. A function with 1,000 loops took 29.5 seconds to compile and now takes 5.
- **WebAssembly:** `contains`, `find`, `replace`, `startswith`, `endswith`, `trim`, `padstart`, `debug`, `floatstr` and `intstr`, and some sums in loops, did not link.

### Fixed: standard library
- **collections:** `tryGet` on a `Vec` of structs or bools read memory outside the element and gave wrong values.
- **text:** `upper` and `lower` damaged some letters (`ł`, `Ń`, `ς`) and text that is not UTF-8. `findFrom` with a start below 0 found nothing, and with a very large start it crashed.
- **regex:** loops over a group that can be empty, such as `(?:.??)*`, matched too much or were refused. Large and nested patterns no longer take quadratic time.
- **csv:** a row with one empty field was written as an empty line and lost when it was read again.
- **files:** `parent("notes.txt")` gave `/`, so a program could write to the root of the disk. `ext` and `relative` were wrong for some paths. `readStr` crashed on a directory and gave nothing for a pipe. `seek` always gave 0. Writing to a full disk was reported as done.
- **iter:** `rangeiter` with a negative step gave nothing, and with the step 0 it never ended.
- **ini and .env:** a comment after an empty value became the value. **datetime:** years before 0. **math in `std.mem`:** `checkedAdd` and `checkedMul` stopped when the result was the smallest int.
- **tensor:** dimensions whose product overflows gave a tensor without memory behind it.
- **Linux: `systemProcesses()`** counted threads.
- **Faster:** `replace`, `debug` and the printing of containers took quadratic time (`replace` on 450 kB: 9 seconds, now milliseconds).
- **physics2d and tilemap:** ray casts on long lines missed small bodies or hit the wrong one, circles very far apart overlapped, and adding bodies or game entities and reading large maps took quadratic time.

### Fixed: processes, threads and the async runtime
- **A started program got every open file, socket and database connection of its parent.** A server that restarted found its port taken while such a child ran.
- **Linux and macOS: a program started after `childStart` or with the async runtime running ignored closed pipes**, so `while true; do echo x; done | head -1` never ended.
- **Two threads that called `thread.spawn` at the same moment** could get the same place: one never ran, or `join` gave the wrong result.
- **Condition variables:** `trylock` was refused while another thread waited. **Channels:** a channel opened just after another was closed could take its receivers, and `tryrecv` with two receivers could wait for ever.
- **A task that was made to yield while it held a mutex** could stop the whole runtime. `std.web` holds such locks.
- **`blocking`:** a job that returned -5 or -9 counted as cancelled or shut down.

### Fixed: network and web
- **`webRequest`** returned an answer that the connection had cut short as complete, and crashed on a negative `maxBody`.
- **A panic in the program's error page (`onError`) ended the server.**
- **HTTP/2:** clients that lower the header table size (nghttp2, hyper-h2) got a connection error on every answer.
- **`std.net`:** two threads that opened a socket at the same moment could get the same handle, and `close` imported from `std.net` crashed.

### Fixed: databases
- **PostgreSQL:** `COPY ... FROM STDIN` waited for ever. It is now an error. **MySQL 5.6 and older:** results were empty and the next statement read the rows of the one before.
- **SQLite:** `dbExec` gave an old count for `CREATE`, `BEGIN` and `COMMIT`, and -1 for `INSERT ... RETURNING`.
- **MongoDB:** decimal and code values changed their type when a document was read and written back, and decimal NaN and Infinity were read wrongly.
- **Statements with many parameters, and `insertMany`,** took quadratic time: 100,000 parameters took 18 seconds.

### Fixed: tools
- **`spm add`** could write a dependency into the wrong table of `salivo.toml`; **`spm remove lib`** deleted every line that begins with `lib`; **`spm update`** lost the capabilities accepted with `spm audit --accept-caps`.
- **`spm clean` and installing a package again followed links** and could delete the files of a linked working copy.
- **`sf run` and `sf build`** could use an old program after a change of the runtime sources or of some `SALIVO_` settings.
- **`salivofmt`, `salivodoc` and the API snapshots of `spm`** took quadratic time: formatting 120,000 lines took 27 seconds and now takes 0.4.

### New
- **`compressAt` and `decompressAt`** in `salivo.std.compress` work on an address and a length. Packing 32 MB takes 69 MB of memory instead of 382 MB with `compress`.
- **`memTrim`** in `salivo.std.mem` gives freed memory back to the system; **`memLean`** keeps a program small from the start, at some cost in speed.
- **A warning when a change is lost:** `bump(get<B>(v, 0))`, where `bump` changes its parameter, changes only a copy of the element.

### Changed
- **`heapPush`, `btreePut`, `btSetAdd` and pushing to a list, queue or stack no longer copy the whole container.** 80,000 pushes on a heap took 11 seconds and now take less than a millisecond.
- **`repeat`, `padstart` and `padend`** take time in proportion to the result: 100,000 characters took 720 ms, now less than 1 ms.
- **Linux: a server gives memory back after a burst of connections.** glibc kept it, which looked like a leak.

## 1.3.34

### Fixed
- **Swapping text parameters could read freed memory:** after `let mut z = b; b = v; v = z; z = b;`, `v` pointed at a text that was already freed. Found by the random ownership programs; 1.2.33 has it too.
- **A struct given to a parameter was never freed** (`p = Point { ... };`) when the function had no other local that owns something.
- **A map stored twice in the same field was never freed** when the second store was in a branch (`p.m = d; if (c) { p.m = d; }`).
- **A field that got its own value back from a function kept it allocated for ever** (`d.items = update(d);`, where `update` stores the vector, map or struct in `d.items` and returns it).
- **Code behind the last `return` of a function was refused** with "MIR control-flow validation failed" (`return 0; outln("x");`). It compiles now and is left out of the program. 1.2.33 has the fault too.
- **Linux and macOS: sending to a closed connection ended the program** without a message (signal SIGPIPE), in `salivo.std.net` and in the database clients. The send now returns an error. Programs that use `salivo.std.runtime` were not affected.
- **`let o: Option<string> = None;` was refused** ("expected 'Option<string>', found 'Option<int>'"), also with `none()` and `Option::None`. Only `Option<int>` was accepted without `none<string>()`.
- **Linux: `listen` with an address that is not an IPv4 address** (`"999.999.999.999"`) succeeded. It now fails, as on Windows.
- **Linux and macOS: `spm` wrote a new secret key or login token before it restricted the file.** For a moment, other users of the machine could read it. The file now belongs to its owner only before the first byte is written, and `spm` stops with an error when it cannot restrict the file.
- **`spm mirror sync`** checks the signatures of every kind of registry event. Deprecated packages, security advisories, releases and rollbacks were missing, and packages with deprecation or ABI data could be refused.
- **`spm` error messages** name the kind of error (`File Error: ...`), show a dependency's path as it is written in `salivo.toml`, and give the server's answer without the protocol version: `Login failed (400 Bad Request)`.

### New
- **`[policy]` in `salivo.toml`:** `deny = ["net", "process"]` refuses every `sf build` and `sf run` of a program that can reach one of these, without a flag on the command line. The error shows the calls that lead there. Kiln builds such a package. See `docs/STAGE_34_6_SUPPLY_CHAIN.md`.
- **`sf check --strict`** also runs `salivolint` and treats its warnings as errors.
- The `AGENTS.md` of `spm new --template fullstack` tells coding agents to run `sf check --strict` and never to edit `[policy]`.
- **`spm audit --caps`** lists what each dependency can reach in the operating system (`net`, `fs`, `process`, `env`, ...) and the calls that lead there. It reads the call graph of the finished program. `spm audit --accept-caps` saves the list in `salivo.lock`; from then on `spm audit` fails when a dependency gains something. See `docs/STAGE_34_6_SUPPLY_CHAIN.md`.

- **Enums with type parameters work with payloads:** `enum Either<L, R> { Left(L), Right(R) }`, `enum Tree<T> { Leaf, Node(T, Vec<Tree<T>>) }`. Match arms know the types of the payloads, generic functions can take and return such enums, and an `impl` can be written for one set of types (`impl Show for Either<int, string>`). `Either::Left(5)` takes its types from the place it stands in (a declared type, a parameter, a field, a result) or from its payloads; where neither tells them, the compiler asks for `Either<int, string>::Left(5)` (SYN031).

### Changed
- **A generic type or function with a wrong number of type arguments is an error** (SYN032). `Box<int, string>` for `struct Box<T>` was accepted.
- Errors show generic types as they are written, `Box<int>` instead of `Box__int`.
- **`total func` accepts what the checks before it make safe:** `if (i >= 0 && i < veclen<int>(v)) { return get<int>(v, i); }`, a counting loop over a vector, a binary search, `a / b` after `if (b < 1) { return 0; }`. Before, `get`, `set` and every int `+ - * / %` were refused. See `docs/SYNTAX_AND_CLEAN_DESIGN_SPEC.md`, section 5.
- **Reading a struct from a vector, deque or map no longer copies it** when the program only reads it or stores it in another container. This concerns structs without containers inside. The compiler builds itself with 18% less CPU time.
- A keyword used as a name (`let global = 1;`) is reported as such (SYN026).
- **Windows: `env()` is about 50 times faster** (4 to 0.08 microseconds with 104 variables set). A build with many functions spent 5% of its time there.
- **Kiln:** loops that convert floats to integers, that end on a sum (`i + d < n`) or that divide by a power of two can run on vectors, registers are chosen by the real nesting of the loops, and small functions are inlined in large callers too.
- `alloczero` clears memory with `memset`. Programs built with Kiln cleared it 8 bytes at a time.

## 1.2.33

### Fixed
- **Windows: `sf` did not find its compiler when it was started by its plain name from `cmd.exe` or from another program**, such as a Python or Node script ("the Stage 3 compiler (salivoc) was not found next to sf"). PowerShell, Git Bash and the VS Code extension were not affected.
- **A variable that was copied with `let mut b = a;` (or `b = a;`) destroyed `a`'s value when `b` was assigned again.** Reading `a` afterwards read freed memory: a panic, a wrong value, or the content of another variable. Both variables now own the value until each of them gives it up. This concerns vectors, maps and structs that hold them; texts and numbers were not affected.
- **A vector, map or struct could be destroyed while the program still read it**, which gave a wrong value or a crash, in five more cases:
  - a variable got the field of the same name: `heads = w.heads;`;
  - the value got a second name inside a block and was read after the block: `{ let z = v; ... } use(v);`;
  - a function assigned one of its parameters and returned it: `func f(p: Tree, q: Tree) -> Tree { p = q; return p; }`. The caller destroyed the wrong argument;
  - a function gave a value a second name and returned a field of the first: `let z = a; return a.v;`;
  - a value found in a map was read after its entry was replaced or deleted: `let x = lookup(m, "k").value; m = delete(m, "k"); use(x);`.
- **Memory was never given back** when the same value was stored in a field twice (`p.e = v; p.e = v;`), when a field was replaced in a struct with two names, when a function handed back a parameter it had replaced, when a parameter was assigned the result of `lookup` (`p = lookup(m, "k");`), and when a function returned the result of another function that stores one of its arguments in a new struct (`return makeOrder(Customer { ... }, items);`).
- **Memory was also never given back** when a map, set or deque read out of a vector or map was changed and stored back (`let q = lookupOr(m, k, ...); m = put(m, k, pushBack(q, 1));`), and when two or more `return` statements put the same matched payload into a new struct.
- **A third name for a value was refused** with "OWN001: 'a' is used after it was moved or dropped": `let b = a; let c = a;`. It is accepted now, and all three names can be read.
- **A variant inside another variant's payload** was refused with "unknown enum variant" when it stood in a call or a literal: `E::Both(7, f(E::Leaf("x")))`.
- **Enum payloads with two type arguments** did not build: `Dir(string, HashMap<string, int>)` and `Dir { files: HashMap<string, int> }`.
- **`atan`** was wrong near 1 and -1 (`atan(1.0)` gave 0.7729 instead of 0.7854), and `atan2` with it. `cbrt` was wrong for very large and very small numbers, `asin` and `acos` were exact to 6 digits only, and `exp` and `log` never returned for infinity. All are now exact to about 15 digits; `log2` and `log10` are exact for powers of 2 and 10.
- **Own types named like a std type** (`Arena`, `Stack`, `Queue`, `Box`, `LinkedList`, `Weak`, ...) could be refused with an error at a line of the std file ("struct literal 'Arena' is missing field 'nodes' (line 401)").
- **Text where a `String` is wanted:** `push<String>(v, "x")`, `put`, `set`, `some<String>("x")`, `ok`, a struct field, a parameter, a variable and a `return` accept a text or a `StrSlice` and make a `String` of it. Before, the containers and results stored a wrong pointer and the program crashed, a function that returned its `String` parameter gave garbage for a text argument, and a text made at run time was freed too early or never.
- **`StrSlice` values stored in a vector, map, deque, Option, Result or struct field** were never freed: 16 bytes for each. `fromUtf8` and `tryFromParts` leaked the same way.
- **Functions that return a parameter on one path and a new value on another** leaked the parameter's value when it was assigned to the variable that receives the result (`d = f(d, x);`).
- **`return some<string>(f(..., vecNew<int>()));`** leaked the text when `f` returns a field of something else (`return v.name;`), the call gets a new container as an argument, and the function has another `return`. The same held for `ok`, `err` and for plain structs.
- **`set<T>(v, i, f(get<T>(v, i)))`** leaked when `f` returns its argument.
- **`v = set<T>(v, i, x);`** ended in an internal compiler error. `set` changes the vector in place and returns nothing; the message now says so (SEM086).
- **A payload inside a pattern was not looked at unless it was a name:** `Some(1) => ...` took every `Some`, and `E::Num(1)` every `E::Num`. Values, ranges, `1 | 2` and variants inside a payload are now tested, at any depth: `Ok(Some("a")) => ...`, `Node::Leaf(Shape::Circle(r)) => r`.
- **A `match` that leaves a value open took its last arm for it.** `match x { 0 => ..., 1 => ... }` ran the second arm for 2, and a `match` on an `Option` without `None` read a value that is not there. The compiler now names the case that has no arm (SEM058). The same holds for a function whose `match` can end without a `return` (SEM056) and for a variant that does not exist in a pattern (SEM022).
- **A whole number where a `float` is wanted, or a `float` where an `int` is wanted, gave garbage:** `half(3)` with a `float` parameter got 0.0, and so did struct fields, enum payloads, `push<float>(v, 1)`, `put`, `some<float>(1)`, `sqrt(16)` and `floatstr(3)`. `let` and `return` already refused it; every place does now (SEM088): write `3.0`, or `n:float`.
- **A struct, container, `Option` or `Result` of the wrong type was accepted as an argument, field, payload or element** and read as if it were the right one: `split(readStr(path), ",")` without `.value`, `push<P>(v, Q { ... })`, a `Vec<string>` for a `Vec<int>`. Only variables, assignments and `return` were checked. All places are checked now (SEM088).
- **`string`, `String` and `StrSlice` in place of each other** in variables, fields, payloads, containers, parameters and results gave garbage in many combinations. Each is converted now, and texts of different types can be compared. A `StrSlice` of a text that nothing stores is an error (SEM087). `"a" + slice` with a `StrSlice` leaked.
- **LLVM builds replaced functions of the program that are named like C library functions** (`exp2`, `cosh`, `fabs`, `log1p`, ...) by the library's. Builds with Kiln were not affected.
- **Missing or extra brackets were accepted:** a source without its last `}` or with one too many was compiled. `{`, `(` and `[` that are never closed, and closing ones without a partner, are errors at their own line (SYN027). A missing `;` before `return` is reported there and no longer as a missing return value.
- **A keyword as a name** (`let in = 2;`, `func match()`, a field `type`) gave errors about the text after it, or none at all. The message now names the keyword (SYN026).
- **`?` in a function that returns no `Result` or `Option`,** or in a place where it cannot return (the condition of a `while`), ended in an internal compiler error. It is explained now (SEM089).
- **A variable could be used after the block that declares it had ended** (`if (x) { let y = ...; } return y.a;`), and a struct, `Option`, `Result`, container or enum with payloads could be read before it had a value (`let p: P; return p.a;`). The program crashed or read an old value. Both are errors now (SEM001). `let x: int;` and `let x: string;` without a value are still 0 and `""`.
- **Text outside every function** (`outln("x");`, `if (...) { ... }` or `int add(int a) { ... }` between the declarations of a file) was left out of the program without a word, and so were a wrong token in an import list, among the fields of a struct, the variants of an enum, the items of a trait or the parameters of a function, a `.` or `::` without a name after it, an import path that ends with a dot or starts with a misspelled `salivo`, and a declaration that followed a `let` or `const` without `;`. Each one is a syntax error at its line now (SYN010, SYN021, SYN024, SYN025, SYN028, SYN029, SEM047).
- **Conversions with `:int`, `:float` and `:str`:** `x:int` of an int, a char or an enum value and `x:float` of a float, a char or an enum value crashed the program, and `x:str` of a text printed its address. All of them work now; `Color::Red:int` and `true:str` do, too. A modifier that does not exist (`{x:foo}`) was left out without a word and is an error now (SYN030).
- **A char or an enum value where a text or a float is wanted** (`len(c)`, a parameter `s: string`) crashed the program, and a text, a float or the value of another enum was taken as an enum. All are errors now (SEM088).
- **Globals:** a value of another type (`global let x: int = "a";`, `x = 2.5;` for an int global) stored garbage and is an error now. The type of a global without one is found for values such as `-1.5`, `("a" + "b")` and `1 < 2`.
- **Calls of built-in functions are checked completely:** the number of arguments (SEM010), the number and names of the type arguments (`mapNew<string>()`, `vecNew<>()`, `maplen<string, Zed>(m)`, SEM004) and their types (`enqueue<int>(q, "a")`, `push<int>(v)`).
- **Numbers for enum variants** (`enum E { A = 5 }`) were ignored: `A` was 0. They are not supported and are an error now (SYN029).
- **The name of a function that needs arguments, used as a number or a text** (`return close;`), ended in an internal error. It is explained at its line now.
- **`==` and `!=` on structs, containers, `Option`, `Result` and enums with payloads** compared addresses, so two equal values were "not equal", and a struct as a key of a map or set was never found again. Both are errors now (SEM091) that say what to compare instead.
- **More mistakes are found at their line:** a container, struct or text as the condition of `if` or `while`, `.is_ok` on an `Option`, `.is_some` on a `Result`, a text or a number, a field given twice in a struct literal, an unknown type in `vecNew<Zed>()`, and `len` or `readStr` of something that is no text.
- **`salivofmt` (and Format Document in the editor) could damage a program:** `if`, `for`, `while` and `return` inside the block of a `match` arm were left out, comments of struct fields moved behind the struct, and `let _ = f();` was refused. It also rewrote `0xFF` as `255`, `a: int` as `int a` and `s:trim` as `trim(s)`. The formatter is new: it writes every token and comment as it is and changes only spaces and line breaks. It compares the result with the source before it writes, keeps line breaks inside parentheses and literals and single blank lines, and formats programs that do not compile yet.
- **`salivolint`, `salivodoc` and the editor stopped at valid code:** `let _ = f();`, a trait method with a parameter `name: type`, `mut` parameters, and `long`, `string` or `as` as a name.
- **Also refused now instead of built or ended in an internal error:** `main` with a result other than `int`, bit operators on floats, and a type with the wrong number of arguments (`Vec<int, string>`). An unknown method is called an unknown method.
- **The name of a function can be returned and compared** (`return add;`, `s.f == add`).
- **`math`:** `atan2` follows the sign of a zero and accepts infinities, as in C. `absfloat(-0.0)` is 0.0.
- **`regex`:** after an empty match the search goes on at the same place, as in Python: `reReplace("a*", "baac", "-")` gives `-b--c-`, and `reSplit` splits at empty matches. `{,n}` means `{0,n}`.
- **`toml`:** names that are defined twice in different ways (a table after a dotted key, a table that is a value), numbers with leading zeros and hexadecimal numbers that are too large are errors, `-9223372036854775808` is accepted, and floats are read exactly.
- **`time.parse`** refuses days that the month does not have (31 April, 29 February 2023). **`datetime.parseIso`** refuses offsets such as `+24:00` and a `.` without digits.
- **`ini`:** a `.env` value that ends with an escaped backslash (`"C:\\"`) is read, and `a = "x" or "y"` in an INI file keeps its quotes. **`base64Decode`** refuses wrong padding (`YQ=`).
- **A `StrSlice` could show a text that was already destroyed**, which gave garbage. `let v = stringslice(makeText(), 1, 4);` now keeps the new text until the block of `v` ends. A program that uses a view longer than its text can live is refused (SEM080): a function that returns a view of a text it made itself, also inside an `Option`, a vector or a struct, and a view that is read after the block of its text. Return a `String` or `string` there.
- **`spawnwith(1000, work)`**, with a number or a text where the function belongs, jumped to that address and crashed. It is an error at its line now (SEM088).
- **`salivolint`:** a file that does not parse is an error and the exit code is 1 (it was 0, "0 errors"). camelCase names are no longer reported, only names of functions, parameters and variables that start with a capital letter. `v == v` is not reported when `v` may be a float: it is the test for NaN.
- **`text.center`** repeated the whole fill text for every missing character (`center("hi", 8, "abc")` had 20 characters). **`ini.getInt`** reads `+17`, and gives the fallback for a lone sign. **`jsonPath(j, "b[]")`** is a missing value, no longer the first element. **`pow`** with a negative exponent gives the whole part of the result (0, or 1 and -1 for the bases 1 and -1) instead of 1, and is fast for large exponents.
- **Functions passed as values** (`filterVec`, `countVec`, `mapToInts`, `sortBy`, `spawnwith`, ...) gave wrong results when a parameter or the result is a `bool`, `byte`, `char`, `float` or `i32`: `filterVec(v, isEven)` could keep every element. **A struct or a text given to such a function** was never freed.
- **`:int` and `:float` of a `byte`** gave a wrong number for a byte read from a vector or a struct (`get<byte>(b, 0):int`).
- **A returned struct literal was never freed** when it held a number read from a parameter next to a vector, struct or `Option` made in the function: `return Node { v: n.v, left: some<Node>(l) };`. A copied tree leaked completely.
- **Database calls** (`dbExec`, `dbQuery`, `dbExecArgs`, ...) never freed a text that was put together for the call, such as `"SELECT * FROM " + name`.
- **The address of a text** (`s.ptr`) that is kept in a variable, struct field or parameter counts as a view of the text, and so do the results of `stepchar`, `fromutf8` and `byteslice`: a program that uses one after the text has ended is refused (SEM080).
- **`strip`, `title` and `center`** treated the bytes of a character such as `é` or `ö` as characters of their own and could cut one in half. `title` also changes the case of letters outside ASCII.
- **`seed` with a negative number** made `range` return values outside its limits. **`fromms(-1500)`** gave a negative number of nanoseconds; it is -2 s and 500,000,000 ns.
- **`stringlen(s)`** did not build in `let n = stringlen(s);`, and `$"{stringlen(s)}"` crashed.
- **`float(x)`, `int(x)`, `string(x)` and `bool(x)`** ended in an internal compiler error. The message now says that they are types, and to write `x:float`, `x:int` or `x:str`.
- **Error messages** showed a function that the program and a standard library module both declare as `math__round`. They show `round`.
- **Swapping two texts gave garbage in a normal build:** after `let t = a; a = b; b = t;` with texts made at run time (or with structs), `b` could read freed memory. Builds with `--backend kiln` were not affected.
- **`let mut b = a; a = other;`** with plain structs: `b` read freed memory when it was assigned again later. All builds were affected.
- **A struct with two names behaved differently from case to case.** After `let b = a;` or `b = a;`, a write such as `b.n = 1` showed in `a` or did not, depending on the backend and on whether the assignment stood in a branch. The rule is now the same everywhere: both names are the same object, as for function parameters. What you store in a field, a vector or a map, or return, is still a copy of a plain struct. If you relied on the copy, build a new value: `let b = Point { x: a.x, y: a.y };`.
- **`put<string, string>(m, k, lookupOr<string, string>(...))`** stored text that was freed right after the call, for new and for existing keys.
- **A struct read out of a vector (`let x = get<Item>(items, i);`) could change or disappear while it was in use.** The compiler leaves out the copy when `x` is only read, and it did so in two cases where it must not:
  - the element was replaced or removed in the meantime under another name, for example when a function gets the same vector, or an object that holds it, twice. The program then read freed memory: a panic or a wrong value;
  - a vector or map inside `x` was changed (`push(x.tags, "new")`, directly, through another variable or in another function). That also changed the element in the vector.
- **`let w = box.items; f(w, box);` read freed memory** when `f` replaces `box.items` before it uses its first argument.
- **An element that holds a map** (or a set or a deque) is not copied when it is read. It was destroyed while still in use when another name removed it with `pop`, `take`, `popFront` or `popBack`, or replaced the whole vector.
- **A variable, parameter or struct field named `string`** built, but read as 0 or as an empty text. Variables and fields named `call`, `block_start`, `block_end`, `if_end`, `for_update`, `for_end`, `while_start`, `while_cond` or `while_end` did not build. All of these are ordinary names now.
- **Linux: a program built with Kiln crashed in `readStr` of a file that reports no size**, such as `/proc/cpuinfo` or `/proc/self/maps`. The buffer for the first 4096 bytes had room for one, so the read overwrote the stack.
- **`let old = env("NAME", "");` changed or became garbage** after `envSet` or `envUnset` of the same variable, on every platform. `env` now returns a text of its own, also when another thread changes the variable at that moment.
- **Error messages and `--trace-ownership`** showed a variable that is declared a second time as `x__b1234`. They show `x`, and `--trace-ownership=x` finds all of them.
- **A loop as the first statement of a function** with constants in its condition (`while (next() + next() * 3 < 200) {}`) did not build with LLVM.
- **A function named like one of the runtime's own functions** did not build. The program now calls its own function, and the runtime keeps calling the other.
- **A comparison of two comparisons was wrong when the first one compared floats:** `(x < y) == (b > 0)` compared the bits of the first result as a float, so it was false when both were true. The same held for texts and for `!=`.
- **Linux and macOS: sending to a closed connection ended the program** without a message (signal SIGPIPE), in `salivo.std.net` and in the database clients. The send now returns an error. Programs that use `salivo.std.runtime` were not affected.
- **Linux: `listen` with an address that is not an IPv4 address** (`"999.999.999.999"`) succeeded. It now fails, as on Windows.

### New
- `sf run --trace-ownership` and `sf build --trace-ownership` print to stderr, with file and line, where the program's values are made, handed over, shared, copied and destroyed, and which ones nothing destroys. `--trace-ownership=NAME` shows one function or variable.

### Changed
- The compiler no longer reads all runtime modules in every compile. `sf check` of a small program takes about a quarter of the time.

## 1.2.32

### Fixed
- **Globals and locals with the same name:** a parameter, local variable or pattern name that is also the name of a `global let` now hides the global inside its scope. Before, the program did not compile or changed the global.
- **Globals of every type:** a `global let` can hold a struct, an Option, a Result, a string, a vector or a map. It keeps its value, its old value is freed when it is replaced, and its fields can be read and assigned. A container assigned to a global was freed while the global still used it.
- **A `String` of `salivo.std.strings` gives its bytes back.** Only its small header was freed. A string whose address was taken with `strtoptr` is freed too.
- **Two modules with a function, constant, struct, enum or trait of the same name:** each module uses its own. This also holds for a type of the program with the name of a std type (`struct DateTime`), and for two std modules with such a type (`time` and `datetime`). Before, private functions with the same name did not compile, and private constants with the same name gave the value of the wrong module without an error.
- **Plain types named like a built-in generic:** a program may declare `struct Vec`, `struct Map`, `struct Slice`, `enum Result { Ok, Err }` or `enum Option { ... }` without type parameters and still use `Vec<T>` or `Option<T>`. Before, the compiler stopped with "cannot resolve destructor".
- **Writing into a container inside a container:** `set<Vec<int>>(get<Vec<Vec<int>>>(vv, 0), 0, x)` changed a copy, so the new value was lost, when the program replaced elements in this way elsewhere.
- `set<Vec<T>>(v, i, push<T>(get<Vec<T>>(v, i), x))` appends in place. It copied the whole vector every time.
- **The absent side of a Result or Option:** `.error` of an `ok` and `.value` of an `err` or `none` read as an empty value of their type. With a struct payload the program crashed.
- **Order of declarations:** a struct can name a type that is declared later in the file or in a module imported later, and `impl Drop` can stand after the struct that holds the type. Before, that destructor never ran.
- `Result<Vec<int>, HashMap<string, int>>` and other nested types with commas are accepted.
- The result of a function that returns nothing is a compile error where a value is needed (SEM086). Before, the variable held a random value.
- `assertEq` on strings is a compile error that names `assertStrEq`: it compared addresses. The same goes for `assertNe`.
- **A parameter that is assigned a field** (`p2 = p1.b; p2.s = "x";`) did not compile: the compiler took it for the type of `p1`. `p2` also stays valid when `p1.b` is replaced later; before, it was freed with the old value.
- Converters work after a call and a field: `load(3).name:upper`. Before, only the field name was taken.
- `v[i]`, and calling a variable that holds a function, give an error that says what to do.
- **Kiln:** `f(a, x * 3 + c)` could pass an old value of `x`.
- **Windows:** paths of more than 260 characters and file names outside the system code page work. `removeFile` reports a failure.
- **`--deny fs`, `process`, `env` and `dynload` (Kiln)** refused every program, even one that only prints, because of the runtime's own crash handling: it reads `SALIVO_BACKTRACE`, loads `dbghelp.dll` and opens the running executable for a backtrace, and ends the process after a stack overflow. Those uses no longer count; any other use of the same calls is still refused. `--caps` lists them on a `runtime:` line.
- **A panic backtrace on Windows** loads `dbghelp.dll` from System32 only. A DLL of that name beside the program was loaded before.
- **`--deny` (Kiln)** let some calls through that belong to a category:
  - `process`: ending another process (`childKill`) and `reboot` on Linux and macOS;
  - `fs`: symbolic links, file versions, icons and font files on Windows; `statx`, `mount`, directory watches and opening a terminal on Linux;
  - `env`: `envList` on Linux;
  - `ui`: every call into `user32` and `gdi32`, also reading the windows of other programs.
- **Long texts:** `salivo.std.text`, `json`, `csv`, `toml`, `regex`, `template` and `encoding` took quadratic time on long strings, on TOML files with many keys or tables and on texts with many regex matches. The time now grows with the length.
- **TOML:** each `[[item]]` has its own sub-tables and dotted keys. Before, `[p.s]` under a second `[[p]]` was refused as a duplicate. The new `tomlFindSubTable` finds the sub-table of an item.
- **Folders without read permission:** `dirlist`, `dircount` and `walkResult` report an error; they gave an empty result.
- **Linux and macOS:** `copyFile` keeps the permission bits, and `spm build --release` writes the program. It found nothing and still reported success.
- **wasm32:** `fromStr`, and `move` and `fill` of `salivo.std.mem`, did not link. The bytes of a `String` are freed, and `isallocated` knows blocks of `alloc`.
- `sf` finds `func main` anywhere in a line and ignores a `main` in a comment. A package is rebuilt when the runtime sources changed.
- `salivofmt`, `salivolint` and `salivodoc` print the release version, and `spm test` says how many files in folders under `tests/` it left out.

### New
- `salivo.std.fs`: `dirEntries` (names as a vector, so a name with a line break stays whole), `fileKind` (what a path is, without opening it) and `pathClean` (resolves `.` and `..`).
- `salivo.std.io`: `stdoutOk` says whether the text of `out` and `outln` arrived.
- **macOS:** `salivo.std.sys` gives the process list, the program of a process, memory, CPU time, disk capacity and network bytes, and drives terminals; `shellOpen` works.

## 1.2.31

Salivo's tools are now written in Salivo, `sf` checks programs with the self-hosted compiler alone, and functions can promise not to panic.

### New
- **`total func`:** a function marked `total` is a compile error if any path in it can panic. Int `+ - * / %`, `get`, `panic`, `unwrap` and calls to functions that are not total are rejected, with a message that names the replacement (`checkedAdd`, `tryGet`, `unwrapOr`, ...). Running out of memory and loops that never end are outside the promise.
- **The tools are Salivo programs:** `sf`, `spm`, `salivofmt`, `salivolint`, `salivodoc` and `salivo-lsp`. The macOS SDK no longer needs Homebrew's `llvm@16` (building for `wasm32` on a Mac still needs an LLVM with a WebAssembly target).
- **One front end:** `sf build`, `sf run` and `sf check` report every error of the self-hosted compiler, with file, line and column, also inside packages.
- Std: `tryGet`, `checkedDiv`, `checkedRem`, `wrappingAdd`, `wrappingSub`, `wrappingMul`, `salivo.std.toml`, `salivo.std.jsonrpc`.

### Fixed
- **Struct literals with fields in another order than declared** (`P { s: "a", n: 1 }` for `struct P { n: int, s: string }`) stored the values in the wrong fields and could crash.
- **A value stored in a vector, struct or Option and read again after that object was gone** gave wrong results, for example a `Vec` put into a struct inside a loop.
- **Types named like a generic parameter** (`struct T`, `enum E`) crashed or did not compile next to the standard collections.
- `match` inside a `match` arm did not compile; a pattern name could be mixed up with a struct field or an inner variable of the same name.
- `o = none<string>()` was rejected; `p = some<A>(..)` followed by `p.value.a` did not compile; methods on an Option's payload (`o.value.name()`) were not found.
- An Option that received a `lookup` result freed the map's value.
- **Memory leaks:** none of the 125 test programs that can be measured leaks, on either backend. Results passed straight into another call, values built with `push(vecNew<T>(), x)`, struct fields that are replaced, and Options written without type arguments are freed.
- **A vector stored in another vector next to itself** (`v = push<Vec<string>>(v, get<Vec<string>>(v, 0))`), a saved struct field written back in a loop, and a parameter assigned to itself and then stored in an Option or Result were freed too early.
- A parameter that receives a new value owns it, and a second name for a vector may grow it: neither leaks.
- **`spm run` and `spm build` on a new project** could leave an empty program: copying a file onto itself emptied it. Empty programs in the cache are ignored, and a failed copy is reported.
- Kiln: moving an instruction out of nested loops no longer doubles the code for every nested loop.
- `salivofmt` and `salivolint` read large files without copying the source for every token (a 123 KB file: 1340 ms to 36 ms for the formatter, 1148 ms to 35 ms for the linter).
- Compiling the compiler itself needs 2.2 GB instead of 7.5 GB.
- **The shipped tools run on every x86-64 CPU.** Earlier packages were tuned to the CPU of the build machine and could stop with "Illegal instruction" on an older one.
- **`sf run` and `sf build` on arm64 Linux** failed with clang older than 15 (`-march=native` is not supported there).
- **`--deny net` (Kiln, Windows)** let programs with network calls through when Windows lists the call by number: every Winsock import now counts as `net`, and an unnamed import is refused under any `--deny` policy.
- `let x = get(v, 0)` without a type passed `sf check` and failed to build: the element type is inferred from the declaration of `v`, otherwise `sf check` reports it.

### Changed
- A directory without `salivo.toml` is an error that names the fix; earlier versions built it with the old pipeline.
- `sf bootstrap --seed rust` no longer works: the bootstrap starts from a Stage 3 compiler.

## 1.1.29

The 1.1 line: Kiln, Salivo's own native code generator, ships in every installer.

### Kiln (`SALIVO_BACKEND=kiln`)
- Builds Windows x64 (PE), Linux x86-64 and arm64 (ELF, static musl) and macOS arm64 (Mach-O, ad-hoc signed) executables without LLVM: its own optimizer, register allocator, instruction selection, object writers and linkers.
- Optimizer work since 1.0: register value classes, division by constants (magic multiply, hoisted out of loops), an i64 lane vectorizer, guarded-store if-conversion, argmin/argmax loops, 32-bit narrowing of 64-bit arithmetic whose upper half is unused, float literals folded at compile time.
- Capability policies (`SALIVO_DENY`, `SALIVO_CAP_MANIFEST`), the resource Ledger and the machine-code certificate (`SALIVO_BUDGET`, `SALIVO_CERTIFY`) work on every Kiln target.

### Breaking Changes
- **Immutable `let` enforcement (DR.1):** Plain `let` bindings are now immutable; user programs that reassign or compound-assign (`=`, `+=`, `-=`, etc.) a plain `let` variable (including rebinding a `Vec` with `v = push<T>(v, val)`) must add `mut` (`let mut x`). Struct field writes (`p.x = 1`), collection element/mutator calls, `global let`, and inner-block shadowing remain allowed.
- **Field writes through a plain `let` are rejected** (`let p = Point { ... }; p.x = 1;`): declare it `let mut`.
- **A struct literal must set every field**, and an enum may not declare the same variant twice.
- **Shift amounts are masked by 63** on both backends (`x << 64` is `x << 0`).
- **Every NaN prints `nan`** (no more `-nan(ind)` on Windows).
- **A stack overflow exits with code 134 and a message** instead of a bare access violation.

### Fixed
- Generic functions whose type parameters share names with the struct they build (`swap<A, B>` returning `Pair<B, A>`).
- Fields of a generic struct instance keep their type in the self-hosted compiler (`Box<int>`'s `value` is an `int`, not `Any`).
- A discarded call result (`f(x);`, `let _ = f(x);`) is dropped at the end of the statement.
- `Vec` `remove`, `insert` and `swapRemove` with an out-of-range index panic with a message instead of corrupting memory.
- `:slice` clamps out-of-range bounds; `%` on floats; float unary minus; exact `round`; accurate `sin` and `cos` for large arguments; full-length float text; `BinaryHeap` drains completely; `spawnwith(f, 0)`; `close` on a channel; `\u{...}` and `{{ }}` in template strings.
- `sf build` / `spm build` / `spm run` on a package rebuild when any module changes, not only `src/main.sal`; also when a dependency, the standard library, the compiler or a build setting changes.
- Kiln executables are marked executable on macOS and Linux.
- Runtime strings returned by several file, graphics and network calls are no longer leaked.
