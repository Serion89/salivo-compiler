# `@salivo/json`

High-performance JSON parser, serializer, and DOM AST builder for the **Salivo Programming Language**.

---

## Installation

Add to your `salivo.toml`:

```toml
[dependencies]
"@salivo/json" = "1.0.0"
```

---

## Quick Start

```salivo
module main;

><salivo_json::{parse, stringify, JsonValue};

func main() -> int {
    string input = "true";
    let res = parse(input);
    match res {
        Result.Ok(val) => {
            outln("Parsed successfully!");
        },
        Result.Err(e) => {
            outln("Error parsing JSON");
        }
    }
    return 0;
}
```

---

## Performance & Security Notes

- **Zero-Copy Parsing**: String slices are preserved where possible without redundant heap allocations.
- **Recursion Guard**: Parser enforces a max nesting depth limit of 128 to prevent stack overflow vulnerabilities.
