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

### Law 7: Automatic Terminal Flushing
- All interactive console output (`out`, `outln`) guarantees `stdout` flushing before terminal input (`in()`).

