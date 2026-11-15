# `@salivo/log`

Structured logging facade with colored console and JSON output appenders for **Salivo**.

```salivo
module main;

><salivo_log::{info, warn, error};

func main() -> int {
    info("Server starting up...");
    warn("High memory usage detected");
    error("Failed to connect to database");
    return 0;
}
```
