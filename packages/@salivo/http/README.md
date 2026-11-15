# `@salivo/http`

High-performance async HTTP/1.1 & HTTP/2 client and server framework for **Salivo**.

---

## Quick Start

```salivo
module main;

><salivo_http::{get, Response};

func main() -> int {
    let res = get("https://salivo.org");
    match res {
        Result.Ok(resp) => {
            outln("HTTP Request Success!");
        },
        Result.Err(e) => {
            outln("HTTP Error");
        }
    }
    return 0;
}
```
