# Salivo Modern Clean Syntax & Language Design Rules

> **Standard Specification**: Modern Type Integrity, Postfix Modifiers, String Interpolation, Stream Header Imports, and Design Integrity Rules.

---

## 1. Executive Summary & Design Vision

The Salivo language combines clean type integrity, expressive stream syntax, and systems programming performance:
1. **Zero-Underscore Standard on Data Types:** All structs, enums, traits, and type annotations strictly use PascalCase (`Point`, `Option`, `Result`, `UserProfile`) and clean fields (`value`, `error`, `isOk`).
2. **Flexible Function & Variable Naming:** Functions and variables can freely use `camelCase` or `snake_case` with underscores (`path_join` or `pathJoin`, `assert_eq` or `assertEq`, `user_id` or `userId`), making C/FFI interop and systems code natural.
3. **Exclusive Stream Header Imports (`><`):** Distinctive `><` syntax for all imports (`><salivo.std.core::{assert, assertEq};`).
4. **Postfix Modifiers (`:modifier`)** for type conversions and string transformations (`value:trim:upper`).
5. **First-Class Formatted String Interpolation (`$"..."`)** with in-expression modifier chaining.
6. **1-Word Expressive Global Builtins** (`in()`, `out()`, `outln()`, `len()`, `str()`, `env()`, `panic()`).
7. **Clean Dot-Namespaced Modules** (`salivo.std.math`, `salivo.std.io`, `salivo.std.collections`).

---

## 2. Syntax Reference: Old vs. New

### A. Terminal Input & Type Conversion

| Intent | ❌ Old Verbose Syntax (BANNED) | ✅ New Modern Clean Syntax |
| :--- | :--- | :--- |
| **Integer Input** | `let x = salivo_string_to_int(salivo_read_line());` | `let x = in():int;` |
| **Float Input** | `let f = salivo_string_to_float(salivo_read_line());` | `let f = in():float;` |
| **String Input** | `let s = salivo_read_line();` | `let s = in();` or `let s = input();` |
| **String to Int** | `let num = std_convert.string_to_int(str_val);` | `let num = str_val:int;` or `strInt(str_val)` |
| **Int to String** | `let txt = std_convert.int_to_string(num_val);` | `let txt = num_val:str;` or `intStr(num_val)` |
| **Float to Int** | `let i = salivo_float_to_int(f_val);` | `let i = f_val:int;` |

---

### B. String Operations & Modifiers

| Operation | ❌ Old Syntax (BANNED) | ✅ New Modern Clean Syntax |
| :--- | :--- | :--- |
| **Trim Whitespace** | `let clean = salivo_trim(raw);` | `let clean = raw:trim;` or `trim(raw)` |
| **Uppercase** | `let up = salivo_to_upper(raw);` | `let up = raw:upper;` or `upper(raw)` |
| **Lowercase** | `let low = salivo_to_lower(raw);` | `let low = raw:lower;` or `lower(raw)` |
| **Length** | `let l = salivo_string_len(raw);` | `let l = raw:len;` or `let l = len(raw);` |
| **Substring / Slice** | `let sub = salivo_substring(raw, 0, 5);` | `let sub = raw:slice(0, 5);` or `slice(raw, 0, 5)` |
| **Chained Transforms** | `salivo_to_upper(salivo_trim(raw))` | `raw:trim:upper` |
| **Chained Slice & Length** | `salivo_string_len(salivo_substring(salivo_trim(s), 0, 10))` | `s:trim:slice(0, 10):len` |

---

### C. Output & Formatted String Interpolation

| Output Style | ❌ Old Syntax (BANNED) | ✅ New Modern Clean Syntax |
| :--- | :--- | :--- |
| **Formatted Output** | `outln("Winner: " + name + " (Score: " + std_convert.int_to_string(score) + ")");` | `outln($"Winner: {name:trim:upper} (Score: {score})");` |
| **Multi-Variable Line** | `out("A: " + a + " B: " + b + "\n");` | `outln($"A: {a} | B: {b} | Max: {max_val}");` |
| **Environment Variable** | `salivo_get_env("PORT")` | `env("PORT", "8080")` |

---

## 3. Real-World Code Example

### Finding the Greatest of 3 Numbers (`greatest_of_three.sal`)

```salivo
func find_max(ashu: int, vashu: int, kashu: int) -> int {
    if (ashu >= vashu && ashu >= kashu) {
        return ashu;
    }
    if (vashu >= ashu && vashu >= kashu) {
        return vashu;
    }
    return kashu;
}

func main() -> int {
    out("Enter value for Ashu: ");
    let ashu = in():int;

    out("Enter value for Vashu: ");
    let vashu = in():int;

    out("Enter value for Kashu: ");
    let kashu = in():int;

    let winner = find_max(ashu, vashu, kashu);
    outln($"========================================");
    outln($"Highest Value: {winner}");
    outln($"========================================");
    return 0;
}
```

---

## 4. Mandatory Architectural Rules for Developers & AI Agents

### Law 1: Zero-Underscore Standard on Data Types
- Structs, enums, traits, and type annotations must **never** contain underscores (`_`). PascalCase strictly (`Point`, `Option`, `Result`, `UserProfile`).
- Struct fields use clean identifiers (`value`, `error`, `userId`, `isOk`).

### Law 2: Flexible Function & Variable Naming
- Functions, method names, and variable bindings **can** freely use underscores or camelCase (`path_join` or `pathJoin`, `assert_eq` or `assertEq`, `user_id` or `userId`).

### Law 3: Zero Internal Prefix Leakage
- Backend runtime symbols in C (e.g. `salivo_task_enqueue`, `salivo_read_line`) are internal implementation details.
- **NEVER** leak internal prefixes (`salivo_`, `sal_`, `crt_`, `__`) into the Salivo user surface language or standard library modules.

### Law 4: Exclusive Stream Header Imports (`><`)
- All imports use `><` (`><salivo.std.core::{assert, assertEq};`). Legacy `import` and flat `><std_core;` headers are forbidden.

### Law 5: Postfix-First Modifiers & Interpolation
- Any type cast (`int`, `float`, `str`, `bool`) or common single-argument transform (`trim`, `upper`, `lower`, `len`) is available as a postfix modifier (`value:modifier`).
- Formatted output uses `$"..."` string interpolation.

### Law 6: Clean Dot Namespacing for Libraries
- Standard library modules use clean dot notation (`salivo.std.collections`, `salivo.std.math`, `salivo.std.fs`).
- **Errors in new std code (since 1.3.36):** a function that can fail gives a `Result`. Its error is `Error` of `salivo.std.error`, or a struct of the module with a `kind` (an enum) and a `message`, with an `impl ToError`. Never -1, `""` or `false`.
- An error enum that has been released gets no new value: an old `match` over it must stay complete. Use `Other` with a message.
- A function that gives a `Result` beside an older one without it has the same name with `Try` at the end (`copyFile`, `copyFileTry`).

### Law 7: Automatic Terminal Flushing
- All interactive console output (`out`, `outln`) guarantees `stdout` flushing before terminal input (`in()`).


---

## 5. Total Functions (`total func`)

A function marked `total` is a compile error (SEM085) if any path in it can panic:

```salivo
total func safeDiv(a: int, b: int) -> Result<int, string> {
    let q = checkedDiv(a, b);
    if (q.is_some) { return ok<int, string>(q.value); }
    return err<int, string>("division by zero");
}
```

`total` is a keyword only directly before `func` (`pub total func`, and methods in an `impl`). A variable, field or function named `total` is an ordinary name.

**The check is a whitelist.** A total function may use: float arithmetic, comparisons, bit operations and shifts, bool logic, string `+` and templates, `if`, `match`, loops, recursion, `?`, struct, enum, `Option` and `Result` constructors, and calls of other total functions. Anything else is an error that names the operation and says what to use instead:

| Rejected, unless a check before it proves it safe (see below) | Use instead |
| :--- | :--- |
| int `+ - *`, compound forms, unary `-` on an int | `checkedAdd`, `checkedSub`, `checkedMul` (return an `Option`), or `wrappingAdd`, `wrappingSub`, `wrappingMul` |
| int `/ %` | `checkedDiv`, `checkedRem` |
| `get`, `set`, slicing | `tryGet` (returns an `Option`) |
| `panic`, `assert*`, `unwrap`, `:int` and other converters that can fail | return an `Option` or `Result`; `unwrapOr` |
| a call of a function that is not total, an `extern`, a function value, a trait method on a type parameter | mark the callee `total` (it must then pass the check) |
| an operand whose type is not certain | write the type on the binding |

**Checks before the operation count.** `get`, `set` and int arithmetic are accepted where the values are known to be in range:

```salivo
total func at(v: Vec<int>, i: int) -> int {
    if (i < 0 || i >= veclen<int>(v)) { return 0; }
    return get<int>(v, i);              // i is a valid index here
}

total func countAbove(v: Vec<int>, limit: int) -> int {
    let mut n = 0;
    for (let mut i = 0; i < veclen<int>(v); i = i + 1) {
        if (get<int>(v, i) > limit && n < 1000000) { n = n + 1; }
    }
    return n;
}
```

- The compiler follows comparisons with constants, with `veclen(v)` and with other int variables through `if`, `&&`, `||`, `!`, early returns and loops. Counting loops, a binary search and an insertion sort pass as they are usually written.
- A divisor must be known not to be 0. `a / b` also needs `b != -1` or `a` above the smallest int. In practice: `if (b < 1) { return 0; }`.
- A sum in a loop has no upper limit, so `sum = sum + get<int>(v, i)` stays an error. Use `checkedAdd` or `wrappingAdd`.
- What is known about a variable ends when it is assigned something else, and what is known about a vector's length ends when the vector is assigned.
- The check only accepts what it can prove. A function with `match` gets no range analysis, and neither does one that writes a vector's own fields.

A value whose type has an `impl Drop` whose `drop` is not `total` also makes the function non-total. The std total functions are `min`, `max`, `clamp`, `len`, `veclen`, `isEmpty`, `tryGet`, `checkedAdd`, `checkedSub`, `checkedMul`, `checkedDiv`, `checkedRem`, the `wrapping*` family, and the `Option` and `Result` helpers such as `unwrapOr`, `isSome` and `isOk`.

**What `total` does not promise.** Two limits are outside the promise: running out of memory (an allocation can fail), and a loop or recursion that never ends (the function does not return, and a runaway recursion overflows the stack). A total function never panics and does not abort on a bad input, but it can still run forever or run out of memory.

A generic total function is checked for each type it is used with; one that is never called is not checked.
