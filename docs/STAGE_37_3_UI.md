# Stage 37.3 — Reactive UI (`@salivo/ui`)

`@salivo/ui` is shipped as the standard module `salivo.std.ui` (`std/ui.sal`). Packages are built
by the Rust pipeline, which has no wasm32 target, so a browser library has to be a std module like
`salivo.std.web` and `salivo.std.db`. It builds on Stage 37.2 (`salivo.std.browser`) for every DOM
operation; it has no JavaScript of its own.

```salivo
><salivo.std.browser::{domById};
><salivo.std.ui::{signalNew, signalGet, signalSet, component, mount, uiEl, uiAttr, uiOn, uiText, uiAdd};

global let mut g_count: int = 0;

func inc(ctx: int) -> int {
    signalSet(g_count, signalGet(g_count) + 1);
    return 0;
}

func Counter(ctx: int) -> int {
    g_count = signalNew(0);
    return <div class="counter">
        <span>{g_count}</span>
        <button on:click={inc}>"+1"</button>
    </div>;
}

func main() -> int {
    mount(domById("app"), component(Counter, 0));
    return 0;
}
```

Verification: `python scripts/stage37_2_37_3.py` writes `STAGE_37_3_VERIFICATION_REPORT.json`.

## Architecture: fine-grained signals

Chosen over a virtual DOM because Stage 3 has no closures and no heap-allocated trees to diff
cheaply, while it does have function values and integer handles. Each binding is a small effect
that owns one DOM node, so a signal write reaches exactly the nodes that read the signal:

```
signalSet ─▶ subscribers (dependency edges) ─▶ queue ─▶ binding effect ─▶ one DOM write (37.2)
```

Nothing re-renders a component. Component functions run once, to build their DOM.

All state lives in one table of fixed-size records in linear memory (signals, effects, components,
dependency edges, owned resources, callback handlers). Ids carry the record kind and a 16-bit
generation: a stale id is rejected, never resolved to a newer record.

## Signals and effects

| Function | Meaning |
| --- | --- |
| `signalNew(v)`, `textSignal(s)` | New int / text signal, owned by the current owner. |
| `signalGet(id)`, `textGet(id)` | Read; inside an effect the read is a dependency. A stale id panics. |
| `signalSet(id, v)`, `textSet(id, s)` | Write; writing the current value notifies nobody. −10 if disposed. |

`signalGet` / `signalSet` take only int signals and `textGet` / `textSet` only text signals; the
other kind panics (`ui: textSet: an int signal is not a text signal`). Bindings (`{s}`, `k={s}`,
`if={s}`) accept both kinds.
| `signalDispose(id)` | Drops it and its subscriptions. Second dispose: −10. |
| `effectNew(fn, ctx)` | Runs `fn(ctx)` now and whenever a signal it read changes. |
| `effectDispose(id)` | Stops it (and what it created). Second dispose: −10. |
| `batch(fn, ctx)` | Runs `fn(ctx)` with writes deferred to its end. |
| `uiStat(k)` | Live signals, effects, components, edges, resources, handlers; effect runs; binding DOM writes. |

Dependencies are recorded on every run: an effect depends on exactly what its last run read, and
reading the same signal twice is one dependency. An effect that creates effects owns them; they are
disposed before it runs again, and when it is disposed. An effect may dispose itself while running.

## Scheduling and order

Updates are synchronous; there is no extra event loop or microtask scheduler.

- A write outside a callback runs the affected effects before `signalSet` returns.
- In a UI callback (`on:event`, `uiTimeout`, `uiInterval`, `uiFetch`) and inside `batch`, writes
  only queue effects; the queue is flushed once when the callback returns. Three writes to one
  signal in a click handler update its text once.
- A queued effect runs once per flush. Effects run in FIFO order of first invalidation; one write
  invalidates its subscribers in the order they subscribed.
- Effects run while flushing may write signals; their subscribers join the same flush.
- Cycles: an effect that re-runs more than 100 times in one flush is a reactive cycle; the program
  panics with `ui: reactive cycle: an effect re-ran 100 times in one update` instead of hanging the
  page. A self-write that converges (e.g. clamp to 5) is fine.

After a callback returns, the DOM reflects every signal written in it.

## Components and ownership

```salivo
let c = component(Card, ctx);   // runs Card(ctx) once, with c as owner; Card returns its root node
mount(parent, c);               // append the root
mountBefore(parent, c, other);  // insert before another component (keyed insert / reorder)
unmount(c);                     // detach and dispose; second unmount is -10
```

Everything created while a component (or effect) is the owner belongs to it: signals, effects,
elements, listeners, timers, fetches and child components. `unmount` detaches the root, then
disposes them newest first: effects stop, listeners are removed, timers cancelled, fetches aborted,
host handles released, children disposed. A record disposed earlier removes its own entry from its
owner, so long-lived components do not accumulate entries.

A callback registered through `on:` / `uiTimeout` / `uiInterval` / `uiFetch` receives its
component's `ctx`, runs with that component as owner, and is never called after the component is
disposed (its registration is gone, and the dispatcher also checks the owner's generation).

There are no closures: per-item state reaches a handler through a child component's ctx:

```salivo
func Bump(ctx: int) -> int { return <button on:click={bump}>"+"</button>; }   // bump(ctx = signal)
func Item(ctx: int) -> int {
    let count = signalNew(0);
    return <li>{count}<Bump ctx={count}/></li>;
}
```

## Template syntax

A template is an expression starting with `<`:

```
element := '<' name attr* ( '/>' | '>' child* '</' name '>' )
attr    := name '=' "text"              static attribute
         | name '=' {signal}            attribute bound to a signal
         | 'on:' event '=' {handler}    event listener, handler: func(int) -> int
         | 'if' '=' {signal}            conditional (child elements only)
child   := element | "text" | {expr}
expr    := a signal (reactive text), a component id, or a DOM node handle
name    := lower-case letters, digits and '-' (aria-label, data-id); attribute names may also
           be keywords (for, type)
<Name ctx={expr}/>                      a component: Name is a func(int) -> int
```

Text between tags must be a string literal: `<p>"Hello "{name}</p>`. Text is always a text node;
`"<b>x</b>"` shows those characters and is never parsed as HTML.

### Lowering

Both front ends — the host compiler (`crates/salivo_frontend/src/parser.rs`, `parse_template`)
and Stage 3 (`compiler/stage3/parser.sal`, `parseTemplate`) — lower a template to calls of the
`salivo.std.ui` builders, which then go through ordinary semantic analysis and code generation:

| Template | Lowered call |
| --- | --- |
| `<tag` | `uiEl("tag")` |
| `k="v"` | `uiAttr(n, "k", "v")` |
| `k={s}` | `uiBind(n, "k", s)` |
| `on:e={h}` | `uiOn(n, "e", h)` |
| `"text"` child | `uiText(n, "text")` |
| `{x}` or `<child>` | `uiAdd(n, x)` |
| `<child if={s}>` | `uiAddIf(n, child, s)` |
| `<Comp ctx={e}/>` | `uiComp(Comp, e)` |

`<div class="c">{s}</div>` is `uiAdd(uiAttr(uiEl("div"), "class", "c"), s)`. A file that uses
templates imports the builders it uses from `salivo.std.ui` (missing ones are reported as
undeclared).

### Validation

The parser rejects, with a `template:` diagnostic: unclosed or mismatched tags, invalid element
names, duplicate attributes, attributes without a value, unknown directives (`bind:x`), event
bindings without `{handler}`, interpolated text (`$"..."`), bare words between tags, `if` on the
root, components with children or attributes other than `ctx`. The semantic analyzer then checks
the lowered calls: a string where a signal or node is expected (`{"x"}`, `title={"x"}`) is a type
error. A failed template produces no module. A handler is an `int` function value at the type
level, so passing a non-function integer is not caught at compile time (it traps at the call).

## Rendering semantics

| Binding | DOM work on change |
| --- | --- |
| `{signal}` | `textContent` of its own text node |
| `k={signal}` | `setAttribute(k, value)` |
| `if={signal}` | insert the element before its anchor (an empty text node) or remove it; the same element comes back |
| list of components | `mountBefore` / `unmount` move or drop exactly those roots |

DOM identity is preserved across updates and reorders. Conditional content keeps its position.

## Async state

```salivo
func Loader(ctx: int) -> int {
    g_status = textSignal("loading");
    uiFetch("GET", "/api/data", "", "", loaded);   // aborted if Loader is unmounted first
    return <p>{g_status}</p>;
}
```

`loaded` sees the response as `currentEvent()` and writes signals; the UI updates when it returns.

## Errors

| Failure | Behaviour |
| --- | --- |
| template error | compile-time diagnostic; no module |
| stale id in a read / binding | panic `ui: ...: invalid or disposed id` |
| stale id in a write / dispose / unmount | −10 |
| int signal to a text accessor, or text signal to an int accessor | panic |
| component function returns no node | `component` −7 (and `uiComp` panics) |
| a DOM operation fails while building | panic with the browser's message |
| reactive cycle | panic (see Scheduling) |

A panic ends the program; the 37.2 host then detaches all listeners and timers, so a half-updated
UI is never driven further.

## Measurements

`tests/stage37_3/bench.sal` (scenario `bench`), headless Chrome, `-O2`, each workload run once to
warm up and once measured; numbers are in the verification report (`performance`). Typical values
on the reference machine: mount + unmount of a 5-node component with 2 bindings and a listener
≈ 10 µs, one signal write with one bound text node ≈ 0.8 µs, 100 subscribers invalidated by one
write ≈ 3 µs total; linear memory does not grow across repeated mount/update/unmount cycles.

## Full-stack test

`tests/stage37_3/fullstack.sal` (browser, wasm32) talks to `tests/stage37_3/server36.sal`, a native
Stage 36.3 `salivo.std.web` server with CORS: a trusted click runs a handler, `uiFetch` reaches the
server (GET twice, then a preflighted POST), and the response lands in the DOM through a signal.
The verifier builds and starts the server, then drives the page (gate U38).

## Formatting

`salivofmt` prints a template exactly as written (its lowered calls carry the template's source
span), so formatting never turns templates into builder calls.

## Known limitations

- No closures: handlers receive their component's ctx; per-item state goes through child
  components (above).
- No keyed list directive: lists are components mounted, moved (`mountBefore`) and unmounted by key.
- Signals hold `int` or text; floats and structs are not signal values.
- Updates are synchronous within a callback; there is no frame scheduling.
