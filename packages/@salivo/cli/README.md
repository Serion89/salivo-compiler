# `@salivo/cli`

Declarative command-line argument parser with subcommands, auto-help generation, and validation for **Salivo**.

```salivo
module main;

><salivo_cli_parser::{create_app, print_help};

func main() -> int {
    let app = create_app("mytool", "1.0.0", "Awesome CLI tool written in Salivo");
    print_help(app);
    return 0;
}
```
